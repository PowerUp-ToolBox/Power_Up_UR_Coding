import SwiftUI
import AppKit

// MARK: - Theme
//
// The Device first palette (DESIGN v2.72 B, ADR 0019): one flat dark
// surface family, one blue accent, system fonts only. Every text colour
// is at least 4.5:1 on what it sits on and every border or indicator a
// person must see at least 3:1 (the ratios are in v2.72 B). The old names
// at the bottom are aliases of the new tokens, kept while the views move.

enum Theme {

    /// A colour from a 0xRRGGBB literal.
    private static func hex(_ value: UInt32, opacity: Double = 1) -> Color {
        Color(.sRGB,
              red: Double((value >> 16) & 0xFF) / 255,
              green: Double((value >> 8) & 0xFF) / 255,
              blue: Double(value & 0xFF) / 255,
              opacity: opacity)
    }

    // MARK: Surfaces

    /// The window, the header, the footer, the prompt bar and inputs.
    static let window = hex(0x111316)
    /// The settings drawer's panel.
    static let drawer = hex(0x16181D)
    /// Cards, rows and wells.
    static let card = hex(0x1B1E23)
    /// The header and footer rules (decorative).
    static let divider = hex(0x23262C)
    /// The picture's body.
    static let deviceBody = hex(0x23272E)
    /// Hover, and a key with no action.
    static let hover = hex(0x262A31)
    /// Card borders and separators (decorative), the meter's track.
    static let cardBorder = hex(0x2C3037)
    /// A key with an action; the glyph chip.
    static let keyMapped = hex(0x2E333B)

    // MARK: Borders and indicators (3:1 or more)

    /// Inputs, selects, secondary buttons, the toggle's off track, the
    /// picture's outline, the off dot.
    static let controlBorder = hex(0x6B717A)
    /// A key's border, the battery outline, a radio ring.
    static let keyBorder = hex(0x7A808A)
    /// An idle dot, the no-controller dot.
    static let dotIdle = hex(0x80868B)

    // MARK: Text

    static let text = hex(0xF2F2F2)
    /// Text on the accent; the toggle's knob.
    static let textStrong = hex(0xFFFFFF)
    /// Starter pills and the list's action text.
    static let textPill = hex(0xE6E8EB)
    /// The footer nav, an idle chip's text, monospaced text.
    static let textMuted = hex(0xC4C8CE)
    /// Hints, labels and captions.
    static let textSecondary = hex(0xA3A8B0)

    // MARK: Accent

    /// Primary buttons, a toggle that is on, a selected or held key, radios.
    static let accent = hex(0x2F6FEB)
    /// Links, Reset, a lit key's border, the focus ring.
    static let accentText = hex(0x7FA6FF)
    /// A selected pill, chip or card.
    static let accentWash = hex(0x1E2A44)

    // MARK: States

    static let warnBackground = hex(0x2A2113)
    static let warnBorder = hex(0x9A7428)
    static let warnText = hex(0xF7C978)
    /// In use, Allowed, Reachable.
    static let positiveText = hex(0x7FE0A8)
    /// Ready; a battery at 25% or more; the meter.
    static let statusReady = hex(0x34C778)
    /// Listening; a low battery; a destructive request.
    static let statusListening = hex(0xF06A6A)
    /// Working; an approval waiting; test mode's hold owner.
    static let statusWorking = hex(0xF0A35E)
    static let statusSpeaking = hex(0x9B83F0)
    /// The drawer's scrim.
    static let scrim = Color.black.opacity(0.55)

    // MARK: Radii, spacing and type

    enum Radius {
        static let chip: CGFloat = 18
        static let pill: CGFloat = 16
        static let starter: CGFloat = 15
        static let card: CGFloat = 14
        static let toggle: CGFloat = 13
        static let group: CGFloat = 12
        static let banner: CGFloat = 10
        static let control: CGFloat = 8
        static let glyph: CGFloat = 6
        static let gauge: CGFloat = 3
    }

    enum Space {
        /// The header's padding: 14 top and bottom, 24 at the sides.
        static let headerVertical: CGFloat = 14
        static let headerHorizontal: CGFloat = 24
        /// The traffic lights' room at the header's left (hidden title bar).
        static let trafficLights: CGFloat = 78
        static let main: CGFloat = 24
        static let columns: CGFloat = 28
        static let aside: CGFloat = 14
        static let cardPadding: CGFloat = 18
        static let cardGap: CGFloat = 12
        static let rowVertical: CGFloat = 12
        static let rowHorizontal: CGFloat = 16
        static let drawerPadding: CGFloat = 24
        static let groupGap: CGFloat = 20
        /// A button's height, a small button's, and the action menu's.
        static let control: CGFloat = 36
        static let smallControl: CGFloat = 32
        static let actionMenu: CGFloat = 42
    }

    /// The type scale (system font only, DESIGN v2.42 C, v2.72 B).
    enum Fonts {
        static let drawerTitle = Font.system(size: 22, weight: .semibold)
        static let controlName = Font.system(size: 20, weight: .semibold)
        static let body = Font.system(size: 14)
        static let control = Font.system(size: 13)
        static let controlMedium = Font.system(size: 13, weight: .medium)
        static let caption = Font.system(size: 12)
        static let groupTitle = Font.system(size: 12, weight: .semibold)
        static let glyph = Font.system(size: 11, weight: .semibold)
        static let mono = Font.system(size: 12, design: .monospaced)
    }

    /// Disabled controls draw at this opacity.
    static let disabledOpacity = 0.45

    // MARK: Old names (aliases of the tokens above)

    static let accentBright = accentText
    static let accentDeep = accent
    static let bgTop = window
    static let bgMid = window
    static let bgBottom = window
    static let cardFill = card
    static let cardFillRaised = hover
    static let cardStroke = cardBorder
    static let hairline = divider
    static let textPrimary = text
    static let textTertiary = textSecondary
    static let danger = statusListening
    static let success = statusReady
    static let amber = statusWorking
    static let violet = statusSpeaking

    // Type
    static let mono = Font.system(size: 12, weight: .regular, design: .monospaced)
    static let monoSmall = Font.system(size: 11, weight: .medium, design: .monospaced)
    static let badge = Font.system(size: 9.5, weight: .bold, design: .rounded)

    /// Flat now: the accent with no gradient.
    static let accentGradient = LinearGradient(colors: [accent, accent], startPoint: .top, endPoint: .bottom)

    // MARK: Status

    /// The status's colour: the header dot's, and the light bar's hue on a
    /// DualSense (the core's table, DESIGN v2.30, in the palette's tones).
    static func color(for status: AppStatus) -> Color {
        switch status {
        case .noController: return dotIdle
        case .idle: return success
        case .listening: return danger
        case .thinking: return amber
        case .speaking: return violet
        }
    }

    static func symbol(for status: AppStatus) -> String {
        switch status {
        case .noController: return "exclamationmark.triangle.fill"
        case .idle: return "checkmark.circle.fill"
        case .listening: return "mic.fill"
        case .thinking: return "sparkles"
        case .speaking: return "speaker.wave.2.fill"
        }
    }

    /// Statuses that deserve a live, breathing indicator.
    static func isLive(_ status: AppStatus) -> Bool {
        switch status {
        case .listening, .thinking, .speaking: return true
        case .idle, .noController: return false
        }
    }

    // MARK: Actions

    static func symbol(for action: Action) -> String {
        switch action {
        case .none: return "minus"
        case .pushToTalk: return "mic.fill"
        case .sendPrompt: return "text.bubble.fill"
        case .approve: return "checkmark.circle.fill"
        case .reject: return "xmark.circle.fill"
        case .interrupt: return "stop.circle.fill"
        case .stopSpeaking: return "speaker.slash.fill"
        case .replayLastReply: return "arrow.counterclockwise"
        case .toggleTTS: return "speaker.wave.2.fill"
        case .newSession: return "plus.bubble.fill"
        case .showWindow: return "macwindow"
        case .cycleModel: return "cpu"
        case .cycleEffort: return "gauge"
        case .cyclePermissionMode: return "hand.raised.fill"
        case .cycleProject: return "folder.badge.gearshape"
        case .cycleFocus: return "scope"
        case .toggleControlMode: return "antenna.radiowaves.left.and.right"
        case .pushToTalkDraft: return "mic.badge.plus"
        case .sendDraft: return "paperplane.fill"
        }
    }

    /// Short, human label for a mapped action — quotes the text of a fixed prompt.
    static func label(for action: Action) -> String {
        if case .sendPrompt(let prompt) = action {
            let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
            return trimmed.isEmpty ? "Send Prompt…" : "“\(trimmed)”"
        }
        return action.displayName
    }

    // MARK: Buttons

    /// `ControllerButton.symbolName` is the preferred glyph, but a couple of the
    /// gamepad symbols are missing on some systems — resolve once and substitute
    /// something sensible so a legend row never renders blank.
    private static let buttonSymbols: [ControllerButton: String] = {
        var resolved: [ControllerButton: String] = [:]
        for button in ControllerButton.allCases {
            let preferred = button.symbolName
            let exists = NSImage(systemSymbolName: preferred, accessibilityDescription: nil) != nil
            resolved[button] = exists ? preferred : fallbackButtonSymbol(for: button)
        }
        return resolved
    }()

    static func symbol(for button: ControllerButton) -> String {
        buttonSymbols[button] ?? "gamecontroller.fill"
    }

    /// The glyph for any profile's control (DESIGN v2.20): a DualSense
    /// control keeps the button lookup above; another profile's symbol is
    /// used when this macOS has it, and otherwise a neutral stand-in, so a
    /// row never renders blank and never borrows another pad's glyph.
    static func symbol(for control: ControlDescriptor, profileID: String) -> String {
        if profileID == DeviceProfile.dualSenseID, let button = ControllerButton(rawValue: control.id) {
            return symbol(for: button)
        }
        if let cached = controlSymbols[control.symbolName] { return cached }
        let name = control.symbolName
        let resolved = NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil
            ? name : fallbackControlSymbol(for: name)
        controlSymbols[name] = resolved
        return resolved
    }

    private static var controlSymbols: [String: String] = [:]

    private static func fallbackControlSymbol(for symbolName: String) -> String {
        if symbolName.hasPrefix("dpad.up") { return "arrow.up.circle" }
        if symbolName.hasPrefix("dpad.down") { return "arrow.down.circle" }
        if symbolName.hasPrefix("dpad.left") { return "arrow.left.circle" }
        if symbolName.hasPrefix("dpad.right") { return "arrow.right.circle" }
        if symbolName.hasPrefix("l.joystick") { return "l.circle" }
        if symbolName.hasPrefix("r.joystick") { return "r.circle" }
        return "gamecontroller.fill"
    }

    private static func fallbackButtonSymbol(for button: ControllerButton) -> String {
        switch button {
        case .l3: return "l.joystick.press.down.fill"
        case .r3: return "r.joystick.press.down.fill"
        case .cross: return "xmark.circle"
        case .circle: return "circle.circle"
        case .square: return "square.circle"
        case .triangle: return "triangle.circle"
        case .dpadUp: return "arrow.up.circle"
        case .dpadDown: return "arrow.down.circle"
        case .dpadLeft: return "arrow.left.circle"
        case .dpadRight: return "arrow.right.circle"
        case .touchpad: return "hand.point.up.left"
        case .ps: return "house.circle"
        default: return "gamecontroller.fill"
        }
    }
}

// MARK: - Background

/// The window's flat background (DESIGN v2.72 B).
struct AppBackground: View {
    var body: some View {
        Theme.window.ignoresSafeArea()
    }
}

// MARK: - Card styling

struct CardModifier: ViewModifier {
    var padding: CGFloat = 14
    var cornerRadius: CGFloat = 14
    var fill: Color = Theme.cardFill
    var stroke: Color = Theme.cardStroke

    func body(content: Content) -> some View {
        content
            .padding(padding)
            .background(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(fill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(stroke, lineWidth: 1)
            )
    }
}

extension View {
    func powerUpCard(padding: CGFloat = 14,
                     cornerRadius: CGFloat = 14,
                     fill: Color = Theme.cardFill,
                     stroke: Color = Theme.cardStroke) -> some View {
        modifier(CardModifier(padding: padding,
                              cornerRadius: cornerRadius,
                              fill: fill,
                              stroke: stroke))
    }
}

/// Small all-caps section header used across the sidebar.
struct SectionLabel: View {
    let text: String
    var symbol: String?

    var body: some View {
        HStack(spacing: 6) {
            if let symbol {
                Image(systemName: symbol)
                    .font(.system(size: 9, weight: .bold))
            }
            Text(text.uppercased())
                .font(.system(size: 10, weight: .bold, design: .rounded))
                .kerning(1.1)
            Spacer(minLength: 0)
        }
        .foregroundStyle(Theme.textTertiary)
    }
}

// MARK: - Status dot & pill

/// A coloured dot that softly breathes while the app is doing something.
struct StatusDot: View {
    let color: Color
    var pulsing: Bool = false
    var size: CGFloat = 8

    @State private var pulse = false

    var body: some View {
        ZStack {
            Circle()
                .fill(color.opacity(0.35))
                .frame(width: size * 2.1, height: size * 2.1)
                .scaleEffect(pulsing && pulse ? 1.15 : 0.65)
                .opacity(pulsing ? (pulse ? 0.0 : 0.7) : 0.0)
            Circle()
                .fill(color)
                .frame(width: size, height: size)
                .shadow(color: color.opacity(0.9), radius: pulsing ? 5 : 2)
        }
        .frame(width: size * 2.1, height: size * 2.1)
        .animation(.easeOut(duration: 1.3).repeatForever(autoreverses: false), value: pulse)
        .onAppear { pulse = pulsing }
        .onChange(of: pulsing) { _, newValue in pulse = newValue }
    }
}

/// Toolbar pill showing the current `AppStatus`.
struct StatusPill: View {
    let status: AppStatus

    var body: some View {
        HStack(spacing: 7) {
            StatusDot(color: Theme.color(for: status), pulsing: Theme.isLive(status), size: 7)
            Text(status.label)
                .font(.system(size: 11.5, weight: .semibold, design: .rounded))
                .foregroundStyle(Theme.textPrimary)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(
            Capsule(style: .continuous)
                .fill(Theme.color(for: status).opacity(0.16))
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(Theme.color(for: status).opacity(0.35), lineWidth: 1)
        )
        .help(status.label)
    }
}

// MARK: - Session chip

/// Small monospaced capsule used in the top info bar to surface a live session
/// setting (model / effort / permission mode / cost) at a glance.
struct SessionChip: View {
    let symbol: String
    let label: String
    var tint: Color = Theme.accentBright
    /// Tooltip; defaults to the label itself.
    var help: String?

    var body: some View {
        // Device first (v2.72 A.2): a quiet card-coloured pill; the tint
        // marks only the symbol.
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(tint)
            Text(label)
                .font(Theme.Fonts.caption.weight(.medium))
                .foregroundStyle(Theme.textPill)
                .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .frame(minHeight: 28)
        .background(Capsule(style: .continuous).fill(Theme.card))
        .overlay(Capsule(style: .continuous).strokeBorder(Theme.cardBorder, lineWidth: 1))
        .fixedSize()
        .help(help ?? label)
    }
}

// MARK: - Warning banner

/// Compact amber banner for a condition the user needs to act on to unblock a
/// feature (e.g. Remote Control targeting an app/frontmost without
/// Accessibility granted). Deliberately louder than `SessionChip` — this is
/// meant to be noticed, not just glanced at.
struct WarningBanner: View {
    let text: String

    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Theme.amber)
            Text(text)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(Theme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Theme.amber.opacity(0.14))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Theme.amber.opacity(0.35), lineWidth: 1)
        )
    }
}

// MARK: - Battery

/// Little battery pill: outline, proportional fill, percentage, charging
/// bolt. What it shows is `ViewLogic.batteryGauge` (DESIGN v2.64), the rule
/// the Tauri app's view.js plays from the same table.
struct BatteryGauge: View {
    let level: Float?
    var isCharging: Bool = false

    private var gauge: ViewLogic.BatteryGaugeView {
        ViewLogic.batteryGauge(level: level.map(Double.init), isCharging: isCharging)
    }

    var body: some View {
        let gauge = gauge
        HStack(spacing: 6) {
            HStack(spacing: 1.5) {
                RoundedRectangle(cornerRadius: 3.5, style: .continuous)
                    .strokeBorder(Theme.textTertiary, lineWidth: 1)
                    .frame(width: 26, height: 13)
                    .overlay(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(gauge.tint.color)
                            .frame(width: max(2, 22 * CGFloat(gauge.fraction ?? 0)), height: 9)
                            .padding(.leading, 2)
                            .opacity(gauge.fraction == nil ? 0 : 1)
                    }
                Capsule()
                    .fill(Theme.textTertiary)
                    .frame(width: 2, height: 5)
            }
            if gauge.charging {
                Image(systemName: "bolt.fill")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(Theme.success)
            }
            Text(gauge.percent)
                .font(Theme.monoSmall)
                .foregroundStyle(gauge.fraction == nil ? Theme.textTertiary : Theme.textSecondary)
        }
        .help(gauge.help)
    }
}

// MARK: - Empty states

/// Shown when no controller is connected — plain-English pairing steps for
/// the kind of pad the person picks (DESIGN v2.20): nothing is connected, so
/// PowerUp cannot know which one they hold. Opens on the DualSense.
struct PairingHintCard: View {
    @State private var profileID = DeviceProfile.dualSenseID

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Pair your controller", symbol: "dot.radiowaves.left.and.right")
            Picker("Controller", selection: $profileID) {
                Text("DualSense").tag(DeviceProfile.dualSenseID)
                Text("Xbox").tag(DeviceProfile.xboxID)
                Text("Other").tag(DeviceProfile.genericGamepadID)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)
            let hint = ViewLogic.pairingHint(forProfileID: profileID)
            ForEach(Array(hint.steps.enumerated()), id: \.offset) { index, text in
                step(index + 1, text)
            }
            Text(hint.note)
                .font(.system(size: 10.5))
                .foregroundStyle(Theme.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
            Text("No controller? No problem — everything works from the keyboard and the mic button by the prompt box.")
                .font(.system(size: 10.5))
                .foregroundStyle(Theme.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .powerUpCard(fill: Theme.accent.opacity(0.07), stroke: Theme.accent.opacity(0.22))
    }

    private func step(_ number: Int, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text("\(number)")
                .font(.system(size: 9.5, weight: .bold, design: .rounded))
                .foregroundStyle(Theme.accentBright)
                .frame(width: 16, height: 16)
                .background(Circle().fill(Theme.accent.opacity(0.18)))
            Text(text)
                .font(.system(size: 11))
                .foregroundStyle(Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Shown instead of the pairing steps when a controller is connected but the
/// Controller slot is pinned to one that is away (DESIGN v2.7 §B) — the
/// person has nothing to pair; the text comes from
/// `ViewLogic.pinnedControllerAwayNote`.
struct PinnedControllerAwayCard: View {
    let note: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(text: "Controller pinned", symbol: "pin")
            Text(note)
                .font(.system(size: 11))
                .foregroundStyle(Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            Text("The keyboard and the mic button by the prompt box still work.")
                .font(.system(size: 10.5))
                .foregroundStyle(Theme.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .powerUpCard(fill: Theme.accent.opacity(0.07), stroke: Theme.accent.opacity(0.22))
    }
}

/// Centred call-to-action shown when no project folder has been chosen.
struct NoProjectCard: View {
    let chooseAction: () -> Void

    var body: some View {
        VStack(spacing: 16) {
            ZStack {
                Circle()
                    .fill(Theme.accent.opacity(0.14))
                    .frame(width: 84, height: 84)
                Image(systemName: "folder.badge.plus")
                    .font(.system(size: 34, weight: .light))
                    .foregroundStyle(Theme.accentBright)
            }
            .shadow(color: Theme.accent.opacity(0.35), radius: 24)

            VStack(spacing: 6) {
                Text("Choose a project folder")
                    .font(.system(size: 18, weight: .semibold, design: .rounded))
                    .foregroundStyle(Theme.textPrimary)
                Text("PowerUp runs Claude Code inside the folder you pick. Everything you say or type goes to a session started there.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 380)
            }

            Button(action: chooseAction) {
                Label("Choose Folder…", systemImage: "folder")
                    .font(.system(size: 12, weight: .semibold))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
            }
            .buttonStyle(.borderedProminent)
            .tint(Theme.accent)
            .controlSize(.large)
        }
        .padding(30)
        .frame(maxWidth: 460)
        .powerUpCard(padding: 12, cornerRadius: 20, fill: Theme.cardFill, stroke: Theme.cardStroke)
    }
}

// MARK: - Mapping legend

struct MappingLegendRow: View {
    /// Which half of the pair gets the strong line: the action it performs
    /// (legend reading) or the physical button (cheat-sheet reading).
    enum Emphasis { case action, button }

    let control: ControlDescriptor
    let profileID: String
    let action: Action
    var emphasis: Emphasis = .action

    var body: some View {
        HStack(spacing: 9) {
            Image(systemName: Theme.symbol(for: control, profileID: profileID))
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(isUnmapped ? Theme.textTertiary : Theme.accentBright)
                .frame(width: 18, height: 16)
            VStack(alignment: .leading, spacing: 1) {
                Text(primaryText)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Text(secondaryText)
                    .font(.system(size: 9.5))
                    .foregroundStyle(Theme.textTertiary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
            if action.isHoldAction {
                HoldBadge()
            }
        }
        .padding(.vertical, 3)
        .help("\(control.displayName) → \(actionText)")
    }

    private var isUnmapped: Bool { action == .none }

    /// An unmapped button reads as a dash rather than the word "None".
    private var actionText: String {
        isUnmapped ? "—" : Theme.label(for: action)
    }

    private var primaryText: String {
        emphasis == .action ? actionText : control.displayName
    }

    private var secondaryText: String {
        emphasis == .action ? control.displayName : actionText
    }
}

/// Marks an action that records while the button is held down.
struct HoldBadge: View {
    var body: some View {
        Text("HOLD")
            .font(Theme.badge)
            .foregroundStyle(Theme.danger)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .background(Capsule().fill(Theme.danger.opacity(0.16)))
    }
}

// MARK: - Controls card row

/// One line of the slim sidebar "Controls" card: the glyph(s) of every button
/// currently mapped to an action, followed by a plain-English label. Several
/// buttons mapped to the same action share a single row.
struct ControlHintRow: View {
    let controls: [ControlDescriptor]
    let profileID: String
    let label: String

    var body: some View {
        HStack(alignment: .center, spacing: 9) {
            HStack(spacing: 3) {
                ForEach(controls) { control in
                    Image(systemName: Theme.symbol(for: control, profileID: profileID))
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(Theme.accentBright)
                }
            }
            .frame(minWidth: 18, alignment: .leading)

            Text(label)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(Theme.textPrimary)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)

            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .help(helpText)
    }

    private var helpText: String {
        let names = controls.map(\.displayName).joined(separator: " or ")
        return names.isEmpty ? label : "\(names) → \(label)"
    }
}

// MARK: - All buttons cheat sheet

/// Every controller button and what it currently does — opened from the
/// Controls card. Reads the mapping straight from `ConfigStore` (sheets inherit
/// the presenting view's environment) so it is never showing a stale snapshot.
@MainActor
struct AllButtonsSheet: View {
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @Environment(\.dismiss) private var dismiss

    /// The controller in the slot's profile; the DualSense when it is empty.
    private var profile: DeviceProfile { DeviceProfile.shown(forProfileID: controller.active?.profileID) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header

            Rectangle()
                .fill(Theme.hairline)
                .frame(height: 1)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    let mapping = configStore.config.effectiveMapping(forProfile: profile.id)
                    ForEach(profile.controls) { control in
                        MappingLegendRow(control: control,
                                         profileID: profile.id,
                                         action: mapping[control.id] ?? .none,
                                         emphasis: .button)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.visible)

            Rectangle()
                .fill(Theme.hairline)
                .frame(height: 1)

            HStack(spacing: 6) {
                Image(systemName: "slider.horizontal.3")
                    .font(.system(size: 9.5, weight: .semibold))
                Text("Click a button on the picture to change it.")
                    .font(.system(size: 11))
                Spacer(minLength: 0)
            }
            .foregroundStyle(Theme.textTertiary)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
        }
        .frame(width: 420, height: 520)
        .background(AppBackground())
        .preferredColorScheme(.dark)
    }

    private var header: some View {
        HStack(spacing: 10) {
            Image(systemName: "gamecontroller.fill")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(Theme.accentBright)
            VStack(alignment: .leading, spacing: 1) {
                Text("Controller Buttons")
                    .font(.system(size: 14, weight: .semibold, design: .rounded))
                    .foregroundStyle(Theme.textPrimary)
                Text("Every button on the \(profile.displayName) and what it does right now")
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.textTertiary)
            }
            Spacer(minLength: 8)
            Button("Done") { dismiss() }
                .keyboardShortcut(.defaultAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}

// MARK: - Reply text

/// A reply drawn with one level of inline Markdown (bold, italic, inline
/// code, links), line breaks kept, selectable (DESIGN v2.59 B.6). The Last
/// reply card uses it; the stored text is never shortened. A link opens
/// only when it is a web address (DESIGN v2.64 C).
struct ReplyText: View {
    let text: String

    var body: some View {
        Text(Theme.markdown(text))
            // Only a web address opens (DESIGN v2.64 C); SwiftUI's default
            // would open any scheme a reply wrote.
            .environment(\.openURL, OpenURLAction { url in
                ViewLogic.opensReplyLink(url) ? .systemAction : .discarded
            })
            .font(.system(size: 12.5))
            .foregroundStyle(Theme.textPrimary)
            .textSelection(.enabled)
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Push to talk

/// Big circular mic button/indicator. Glows red and shows the live partial
/// transcript while push-to-talk is held.
struct PTTIndicator: View {
    let isActive: Bool
    /// The active hold dictates into the prompt box rather than sending.
    var isDraft: Bool = false
    /// The active draft hold types into the remote session instead of the box.
    var isRemoteDraft: Bool = false
    /// Remote Control mode is on — a click would dictate into the remote
    /// session, and the *idle* tooltip must say so (isRemoteDraft only exists
    /// once a capture is running).
    var isRemoteMode: Bool = false
    let partialTranscript: String
    var hint: String?

    @State private var ring = false

    var body: some View {
        ZStack {
            if isActive {
                Circle()
                    .stroke(Theme.danger.opacity(0.55), lineWidth: 2)
                    .frame(width: 44, height: 44)
                    .scaleEffect(ring ? 1.55 : 0.9)
                    .opacity(ring ? 0.0 : 0.8)
                    .animation(.easeOut(duration: 1.1).repeatForever(autoreverses: false), value: ring)
            }
            Circle()
                .fill(isActive
                      ? AnyShapeStyle(LinearGradient(colors: [Theme.danger, Theme.danger.opacity(0.65)],
                                                     startPoint: .top, endPoint: .bottom))
                      : AnyShapeStyle(Theme.cardFillRaised))
                .frame(width: 44, height: 44)
                .overlay(
                    Circle().strokeBorder(isActive ? Color.white.opacity(0.25) : Theme.cardStroke,
                                          lineWidth: 1)
                )
                .shadow(color: isActive ? Theme.danger.opacity(0.75) : .clear, radius: 16)
            Image(systemName: isActive ? "waveform" : "mic.fill")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(isActive ? Color.white : Theme.textSecondary)
                .symbolEffectCompat(isActive)
        }
        .frame(width: 52, height: 52)
        .onAppear { ring = isActive }
        .onChange(of: isActive) { _, newValue in ring = newValue }
        .help(helpText)
        .accessibilityLabel(isActive ? "Stop recording" : "Start dictation")
    }

    private var helpText: String {
        if isActive {
            if partialTranscript.isEmpty {
                if isRemoteDraft { return "Listening… your words will be typed into the remote session. Click again to stop." }
                return isDraft ? "Listening… your words go to the prompt box. Click again to stop."
                               : "Listening… click again to stop."
            }
            return partialTranscript
        }
        // The keyboard hints card is gone (v2.72 A.5): the chords are here.
        let target = isRemoteMode ? "the remote session" : "the prompt box"
        let chords = "⌘D dictates, ⇧⌘D talks"
        if let hint { return "Click to dictate into \(target). \(chords) — or hold \(hint) on the controller" }
        return "Click to dictate into \(target). \(chords) — no controller needed"
    }
}

/// Banner above the prompt box showing what the mic is hearing right now.
struct PTTTranscriptBanner: View {
    let partialTranscript: String
    /// A draft hold never sends — its empty-transcript copy must not claim it will.
    var isDraft: Bool = false
    /// The draft hold types into the remote session instead of the prompt box.
    var isRemoteDraft: Bool = false
    /// Display name of a non-English recognition language, so a surprising
    /// locale (the #1 cause of garbage transcription) is visible mid-hold.
    var recognitionLanguage: String?

    private var emptyHint: String {
        let base: String
        if isRemoteDraft {
            base = "Listening… release to type the text into the remote session (nothing is sent)."
        } else if isDraft {
            base = "Listening… release to drop the text in the prompt box."
        } else {
            base = "Listening… speak now, release to send."
        }
        guard let recognitionLanguage else { return base }
        return base + " Recognizing \(recognitionLanguage) — change it in Settings → Voice if that's wrong."
    }

    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: "waveform")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Theme.danger)
            Text(partialTranscript.isEmpty ? emptyHint : partialTranscript)
                .font(.system(size: 12.5, weight: partialTranscript.isEmpty ? .regular : .medium))
                .foregroundStyle(partialTranscript.isEmpty ? Theme.textSecondary : Theme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .animation(.default, value: partialTranscript)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(Theme.danger.opacity(0.12))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Theme.danger.opacity(0.35), lineWidth: 1)
        )
        .shadow(color: Theme.danger.opacity(0.25), radius: 12)
    }
}

// MARK: - Helpers

extension Theme {
    /// Renders light markdown (bold/italic/inline code) while keeping line breaks.
    static func markdown(_ raw: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            allowsExtendedAttributes: false,
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible
        )
        if let parsed = try? AttributedString(markdown: raw, options: options) {
            return parsed
        }
        return AttributedString(raw)
    }
}

private extension View {
    /// Gentle scale "pulse" for the mic glyph; plain no-op styling elsewhere.
    @ViewBuilder
    func symbolEffectCompat(_ active: Bool) -> some View {
        self.scaleEffect(active ? 1.06 : 1.0)
            .animation(.easeInOut(duration: 0.25), value: active)
    }
}

// MARK: - Device first controls (DESIGN v2.72 B)

/// The focus ring: 2pt of accent-text, 2pt outside the control, so the
/// surface shows in the gap and the ring never sits on an accent fill.
private struct FocusRing: ViewModifier {
    @Environment(\.isFocused) private var isFocused
    let cornerRadius: CGFloat

    func body(content: Content) -> some View {
        content.overlay {
            if isFocused {
                RoundedRectangle(cornerRadius: cornerRadius + 4, style: .continuous)
                    .strokeBorder(Theme.accentText, lineWidth: 2)
                    .padding(-4)
            }
        }
    }
}

extension View {
    /// Draws the Device first focus ring instead of the system's.
    func powerUpFocusRing(cornerRadius: CGFloat = Theme.Radius.control) -> some View {
        modifier(FocusRing(cornerRadius: cornerRadius)).focusEffectDisabled()
    }
}

/// A filled hover background for text buttons (`hover`).
private struct HoverFill: ViewModifier {
    let cornerRadius: CGFloat
    @State private var hovering = false

    func body(content: Content) -> some View {
        content
            .background(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(hovering ? Theme.hover : Color.clear))
            .onHover { hovering = $0 }
    }
}

extension View {
    func powerUpHover(cornerRadius: CGFloat = Theme.Radius.control) -> some View {
        modifier(HoverFill(cornerRadius: cornerRadius))
    }
}

/// The Device first buttons: primary (accent fill), secondary (outlined),
/// text (accent-text, no frame) and quiet (muted text with a hover fill).
struct PowerUpButtonStyle: ButtonStyle {
    /// `stop` is the engaged Interrupt: listening-red with dark text.
    enum Kind { case primary, secondary, text, quiet, danger, stop }
    var kind: Kind = .secondary
    var small = false

    func makeBody(configuration: Configuration) -> some View {
        StyledButton(configuration: configuration, kind: kind, small: small)
    }

    private struct StyledButton: View {
        let configuration: Configuration
        let kind: Kind
        let small: Bool
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            let radius = Theme.Radius.control
            configuration.label
                .font(small ? Theme.Fonts.caption.weight(.medium) : Theme.Fonts.controlMedium)
                .lineLimit(1)
                .foregroundStyle(foreground)
                .padding(.horizontal, small ? 10 : 14)
                .frame(minHeight: small ? Theme.Space.smallControl : Theme.Space.control)
                .background(RoundedRectangle(cornerRadius: radius, style: .continuous).fill(fill))
                .overlay {
                    if kind == .secondary || kind == .danger {
                        RoundedRectangle(cornerRadius: radius, style: .continuous)
                            .strokeBorder(kind == .danger ? Theme.statusListening : Theme.controlBorder,
                                          lineWidth: 1)
                    }
                }
                .modifier(QuietHover(active: kind == .text || kind == .quiet))
                .contentShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
                .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : Theme.disabledOpacity)
                .powerUpFocusRing(cornerRadius: radius)
        }

        private var foreground: Color {
            switch kind {
            case .primary: return Theme.textStrong
            case .stop: return Theme.window
            case .secondary: return Theme.text
            case .text: return Theme.accentText
            case .quiet: return Theme.textMuted
            case .danger: return Theme.statusListening
            }
        }

        private var fill: Color {
            switch kind {
            case .primary: return configuration.isPressed ? Theme.accent.opacity(0.85) : Theme.accent
            case .stop: return configuration.isPressed ? Theme.statusListening.opacity(0.85) : Theme.statusListening
            case .secondary, .danger: return configuration.isPressed ? Theme.hover : Color.clear
            case .text, .quiet: return Color.clear
            }
        }
    }

    private struct QuietHover: ViewModifier {
        let active: Bool
        func body(content: Content) -> some View {
            if active { content.powerUpHover() } else { content }
        }
    }
}

extension ButtonStyle where Self == PowerUpButtonStyle {
    static var powerUpPrimary: PowerUpButtonStyle { PowerUpButtonStyle(kind: .primary) }
    static var powerUpSecondary: PowerUpButtonStyle { PowerUpButtonStyle(kind: .secondary) }
    static var powerUpText: PowerUpButtonStyle { PowerUpButtonStyle(kind: .text) }
    static var powerUpQuiet: PowerUpButtonStyle { PowerUpButtonStyle(kind: .quiet) }
    static func powerUp(_ kind: PowerUpButtonStyle.Kind, small: Bool = false) -> PowerUpButtonStyle {
        PowerUpButtonStyle(kind: kind, small: small)
    }
}

/// The 44×26 switch: accent when on, control-border when off, a white knob.
struct PowerUpSwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        StyledSwitch(configuration: configuration)
    }

    private struct StyledSwitch: View {
        let configuration: Configuration
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            Button {
                configuration.isOn.toggle()
            } label: {
                HStack(spacing: 12) {
                    configuration.label
                    Spacer(minLength: 0)
                    ZStack(alignment: configuration.isOn ? .trailing : .leading) {
                        Capsule(style: .continuous)
                            .fill(configuration.isOn ? Theme.accent : Theme.controlBorder)
                        Circle()
                            .fill(Theme.textStrong)
                            .frame(width: 20, height: 20)
                            .padding(3)
                    }
                    .frame(width: 44, height: 26)
                    .powerUpFocusRing(cornerRadius: Theme.Radius.toggle)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: configuration.isOn)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .opacity(isEnabled ? 1 : Theme.disabledOpacity)
            .accessibilityRepresentation {
                Toggle(isOn: configuration.$isOn) { configuration.label }
            }
        }
    }
}

extension ToggleStyle where Self == PowerUpSwitchStyle {
    static var powerUpSwitch: PowerUpSwitchStyle { PowerUpSwitchStyle() }
}

/// A drawer group: an uppercase title over a card of rows (DESIGN v2.72 E).
struct SettingsGroup<Content: View>: View {
    let title: String?
    @ViewBuilder var content: Content

    init(_ title: String?, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title {
                Text(title.uppercased())
                    .font(Theme.Fonts.groupTitle)
                    .kerning(0.48)
                    .foregroundStyle(Theme.textSecondary)
                    .accessibilityAddTraits(.isHeader)
            }
            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.group, style: .continuous)
                .fill(Theme.card))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.group, style: .continuous)
                .strokeBorder(Theme.cardBorder, lineWidth: 1))
        }
    }
}

/// One row of a group: a label and its description on the left, the
/// controls on the right. Rows are split by `RowDivider`.
struct SettingsRow<Trailing: View>: View {
    let label: String?
    var detail: String?
    var labelColor: Color = Theme.text
    @ViewBuilder var trailing: Trailing

    init(_ label: String?, detail: String? = nil, labelColor: Color = Theme.text,
         @ViewBuilder trailing: () -> Trailing) {
        self.label = label
        self.detail = detail
        self.labelColor = labelColor
        self.trailing = trailing()
    }

    var body: some View {
        HStack(alignment: .center, spacing: 16) {
            if label != nil || detail != nil {
                VStack(alignment: .leading, spacing: 3) {
                    if let label {
                        Text(label)
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(labelColor)
                    }
                    if let detail {
                        Text(detail)
                            .font(Theme.Fonts.caption)
                            .foregroundStyle(Theme.textSecondary)
                            .lineSpacing(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(minWidth: 180, maxWidth: .infinity, alignment: .leading)
            }
            trailing
        }
        .padding(.vertical, Theme.Space.rowVertical)
        .padding(.horizontal, Theme.Space.rowHorizontal)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension SettingsRow where Trailing == EmptyView {
    init(_ label: String?, detail: String? = nil) {
        self.init(label, detail: detail) { EmptyView() }
    }
}

/// A free-form block inside a group, padded like a row.
struct SettingsBlock<Content: View>: View {
    @ViewBuilder var content: Content

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            content
        }
        .padding(.vertical, Theme.Space.rowVertical)
        .padding(.horizontal, Theme.Space.rowHorizontal)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The 1pt separator between a group's rows (decorative).
struct RowDivider: View {
    var body: some View {
        Rectangle().fill(Theme.cardBorder).frame(height: 1)
    }
}

/// A caption: 12pt, text-2, wrapping.
struct NoteText: View {
    let text: String
    var color: Color = Theme.textSecondary

    init(_ text: String, color: Color = Theme.textSecondary) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(Theme.Fonts.caption)
            .foregroundStyle(color)
            .lineSpacing(2)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The warning style: warn background, warn border, warn text; controls on
/// the right. A destructive one has a listening-red border.
struct WarnBox<Trailing: View>: View {
    let text: String
    var destructive = false
    var cornerRadius: CGFloat = Theme.Radius.banner
    @ViewBuilder var trailing: Trailing

    init(_ text: String, destructive: Bool = false, cornerRadius: CGFloat = Theme.Radius.banner,
         @ViewBuilder trailing: () -> Trailing) {
        self.text = text
        self.destructive = destructive
        self.cornerRadius = cornerRadius
        self.trailing = trailing()
    }

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            Image(systemName: destructive ? "exclamationmark.octagon.fill" : "exclamationmark.triangle.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(destructive ? Theme.statusListening : Theme.warnText)
                .accessibilityHidden(true)
            Text(text)
                .font(Theme.Fonts.control)
                .foregroundStyle(Theme.warnText)
                .lineSpacing(2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
        .padding(.vertical, 10)
        .padding(.horizontal, 14)
        .background(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            .fill(Theme.warnBackground))
        .overlay(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            .strokeBorder(destructive ? Theme.statusListening : Theme.warnBorder, lineWidth: 1))
    }
}

extension WarnBox where Trailing == EmptyView {
    init(_ text: String, destructive: Bool = false) {
        self.init(text, destructive: destructive) { EmptyView() }
    }
}

/// A card in the Device first style: card fill, card border, radius 14.
struct DeviceFirstCard: ViewModifier {
    var padding: CGFloat = Theme.Space.cardPadding

    func body(content: Content) -> some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                .fill(Theme.card))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                .strokeBorder(Theme.cardBorder, lineWidth: 1))
    }
}

extension View {
    func deviceFirstCard(padding: CGFloat = Theme.Space.cardPadding) -> some View {
        modifier(DeviceFirstCard(padding: padding))
    }
}

/// A row-wrapping layout for pills and chips.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6
    var lineSpacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let width = rows.map(\.width).max() ?? 0
        let height = rows.map(\.height).reduce(0, +) + lineSpacing * CGFloat(max(0, rows.count - 1))
        return CGSize(width: proposal.width.map { min($0, width) } ?? width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for index in row.indices {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2),
                                      proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + lineSpacing
        }
    }

    private struct Row {
        var indices: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var row = Row()
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            let next = row.indices.isEmpty ? size.width : row.width + spacing + size.width
            if !row.indices.isEmpty && next > width {
                rows.append(row)
                row = Row()
            }
            row.width = row.indices.isEmpty ? size.width : row.width + spacing + size.width
            row.height = max(row.height, size.height)
            row.indices.append(index)
        }
        if !row.indices.isEmpty { rows.append(row) }
        return rows
    }
}

/// A state dot: `live`/`ready` and the status names filled in their
/// colour, `idle` filled in dot-idle, `off` a hollow ring in
/// control-border, `none` a hollow ring in dot-idle, and `pending` the
/// working colour with a ring in text around it (not colour alone).
struct StateDot: View {
    let state: String
    var size: CGFloat = 10

    var body: some View {
        ZStack {
            switch state {
            case "off":
                Circle().strokeBorder(Theme.controlBorder, lineWidth: 1.5)
            case "none":
                Circle().strokeBorder(Theme.dotIdle, lineWidth: 2)
            case "idle":
                Circle().fill(Theme.dotIdle)
            case "pending":
                Circle().fill(Theme.statusWorking)
                Circle().strokeBorder(Theme.text, lineWidth: 2).padding(-4)
            default:
                Circle().fill(Self.color(state))
            }
        }
        .frame(width: size, height: size)
        .padding(state == "pending" ? 4 : 0)
        .accessibilityHidden(true)
    }

    static func color(_ state: String) -> Color {
        switch state {
        case "listening": return Theme.statusListening
        case "working": return Theme.statusWorking
        case "speaking": return Theme.statusSpeaking
        default: return Theme.statusReady
        }
    }
}
