import SwiftUI
import AppKit

// MARK: - The settings drawer (DESIGN v2.72 E–F, ADR 0019)
//
// Settings open as a drawer on the right of the main window, one section
// at a time. macOS has no Settings scene: the app menu's Settings… item
// (`SettingsMenuItem`) and ⌘, open the drawer, reopening the main window
// first when it was closed. The overlay is its own view observing
// AppState, so the window behind it doesn't redraw when a section opens
// (v1.3 C, v2.72 F.7).

/// The scrim and the panel, over the whole window (footer included).
@MainActor
struct SettingsDrawerOverlay: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .trailing) {
                if let section = appState.shownSection {
                    Theme.scrim
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture { appState.closeSettings() }
                        .accessibilityHidden(true)
                        .transition(.opacity)
                    SettingsDrawerPanel(section: section)
                        .frame(width: min(640, geometry.size.width))
                        .frame(maxHeight: .infinity)
                        .transition(reduceMotion ? .opacity : .move(edge: .trailing))
                }
            }
            .frame(width: geometry.size.width, height: geometry.size.height, alignment: .trailing)
        }
        .ignoresSafeArea(.container, edges: .top)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: appState.shownSection)
        .allowsHitTesting(appState.shownSection != nil)
    }
}

/// The drawer's panel: the head (title, intro, Done, and an approval
/// request while one waits) and the section's groups in a scroll view.
@MainActor
struct SettingsDrawerPanel: View {
    let section: SettingsSection
    @EnvironmentObject private var appState: AppState
    @AccessibilityFocusState private var titleFocused: Bool
    /// Keyboard focus follows VoiceOver's into the drawer (F.1): onto Done,
    /// so a prompt field disabled under the scrim doesn't simply lose it.
    @FocusState private var doneFocused: Bool

    private var text: ViewLogic.SettingsSectionText {
        ViewLogic.settingsSections.first { $0.id == section.rawValue }
            ?? ViewLogic.SettingsSectionText(id: section.rawValue, title: section.rawValue, intro: "")
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .top, spacing: 16) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(text.title)
                            .font(Theme.Fonts.drawerTitle)
                            .foregroundStyle(Theme.text)
                            .accessibilityAddTraits(.isHeader)
                            .accessibilityFocused($titleFocused)
                        Text(text.intro)
                            .font(Theme.Fonts.body)
                            .foregroundStyle(Theme.textSecondary)
                            .lineSpacing(3)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Button("Done") { appState.closeSettings() }
                        .buttonStyle(.powerUpSecondary)
                        .focused($doneFocused)
                        .help("Close \(text.title) (Escape)")
                }
                // An approval request shows here while a drawer is open,
                // never over it (v2.72 F.4).
                PermissionBanner(inDrawer: true)
            }
            .padding(.horizontal, Theme.Space.drawerPadding)
            .padding(.top, 20)
            .padding(.bottom, 16)

            Rectangle().fill(Theme.cardBorder).frame(height: 1)

            ScrollView {
                sectionBody
                    .frame(maxWidth: 760, alignment: .leading)
                    .padding(Theme.Space.drawerPadding)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.automatic)
        }
        .background(Theme.drawer)
        .overlay(alignment: .leading) {
            Rectangle().fill(Theme.cardBorder).frame(width: 1)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(text.title)
        .accessibilityAddTraits(.isModal)
        .onAppear { moveFocusIn() }
        .onChange(of: appState.drawerFocusRequest) { _, _ in moveFocusIn() }
        .onChange(of: section) { _, _ in moveFocusIn() }
    }

    private func moveFocusIn() {
        titleFocused = true
        // After this update: the panel's buttons are only now in the tree.
        DispatchQueue.main.async { doneFocused = true }
    }

    @ViewBuilder private var sectionBody: some View {
        switch section {
        case .devices: DevicesSection()
        case .voice: VoiceSection()
        case .input: WhereInputGoesSection()
        case .feedback: FeedbackSection()
        case .plugins: PluginsSection()
        }
    }
}

/// While a drawer shows, the window behind it is out of reach: disabled
/// and hidden from VoiceOver (the panel is modal, v2.72 F.4).
@MainActor
struct BehindDrawer: ViewModifier {
    @EnvironmentObject private var appState: AppState

    func body(content: Content) -> some View {
        let shown = appState.shownSection != nil
        content
            .disabled(shown)
            .accessibilityHidden(shown)
    }
}

// MARK: - Footer nav (DESIGN v2.72 A.6)

/// A visible "Settings" label, then the five drawers in order. The open
/// one is marked; closing a drawer gives VoiceOver focus back to its entry.
@MainActor
struct FooterNav: View {
    @EnvironmentObject private var appState: AppState
    @AccessibilityFocusState private var focused: SettingsSection?
    @FocusState private var keyFocused: SettingsSection?

    var body: some View {
        HStack(spacing: 4) {
            Text("Settings".uppercased())
                .font(Theme.Fonts.groupTitle)
                .kerning(0.48)
                .foregroundStyle(Theme.textSecondary)
                .padding(.trailing, 8)
                .accessibilityHidden(true)
            ForEach(SettingsSection.allCases, id: \.self) { section in
                let selected = appState.shownSection == section
                Button(title(section)) { appState.openSettings(section) }
                    .buttonStyle(FooterEntryStyle(selected: selected))
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityFocused($focused, equals: section)
                    .focused($keyFocused, equals: section)
                    .help(selected ? "Open now" : "Open \(title(section)) settings")
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 10)
        .padding(.horizontal, 16)
        .background(Theme.window)
        .overlay(alignment: .top) {
            Rectangle().fill(Theme.divider).frame(height: 1)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Settings")
        .onChange(of: appState.shownSection) { old, new in
            if new == nil, let old {
                focused = old
                // After this update, once the footer is enabled again.
                DispatchQueue.main.async { keyFocused = old }
            }
        }
    }

    private func title(_ section: SettingsSection) -> String {
        ViewLogic.settingsSections.first { $0.id == section.rawValue }?.title ?? section.rawValue
    }
}

/// A footer entry: muted text, a hover fill, the accent wash when open.
private struct FooterEntryStyle: ButtonStyle {
    let selected: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.Fonts.controlMedium)
            .foregroundStyle(selected ? Theme.text : Theme.textMuted)
            .padding(.horizontal, 12)
            .frame(minHeight: Theme.Space.smallControl)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous)
                .fill(selected ? Theme.accentWash : Color.clear))
            .powerUpHover(cornerRadius: Theme.Radius.banner)
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous))
            .opacity(configuration.isPressed ? 0.8 : 1)
            .powerUpFocusRing(cornerRadius: Theme.Radius.banner)
    }
}

// MARK: - Settings… in the app menu (DESIGN v2.72 F.6)

/// Replaces the app menu's Settings item. Its ⌘, is display only: the
/// keyboard monitor performs the chord (DESIGN v2.6 C). With the main
/// window closed it opens the window, which then shows the drawer.
@MainActor
struct SettingsMenuItem: View {
    @Environment(\.openWindow) private var openWindow
    @EnvironmentObject private var appState: AppState

    var body: some View {
        Button("Settings…") {
            let closed = appState.mainWindow == nil
            appState.openSettings(nil, reopeningWindow: false)
            if closed { openWindow(id: "main") }
        }
        .keyboardShortcut(",", modifiers: [.command])
    }
}

// MARK: - The main window's hooks

/// Registers the main window with AppState and ends test mode when the
/// window goes out of sight (minimized, hidden, another Space: v2.55 E).
@MainActor
struct MainWindowHooks: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        ZStack {
            WindowAccessor { [weak appState] window in
                appState?.registerMainWindow(window)
            }
            WindowVisibilityObserver { [weak appState] visible in
                if !visible { appState?.setButtonsTestMode(false) }
            }
        }
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
        .onAppear {
            // Kept for reopening the window once it is closed (F.6): a
            // direct call, with the Settings… item only as a fallback.
            let open = openWindow
            appState.mainWindowOpener = { open(id: "main") }
        }
    }
}

/// Hands its window to `onWindow` once it is in one.
struct WindowAccessor: NSViewRepresentable {
    let onWindow: (NSWindow) -> Void

    func makeNSView(context: Context) -> AccessorView {
        let view = AccessorView()
        view.onWindow = onWindow
        return view
    }

    func updateNSView(_ view: AccessorView, context: Context) {
        view.onWindow = onWindow
    }

    final class AccessorView: NSView {
        var onWindow: ((NSWindow) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            // After this layout pass: a published change inside a view
            // update is dropped.
            DispatchQueue.main.async { [weak self] in
                guard let self, let window = self.window else { return }
                self.onWindow?(window)
            }
        }
    }
}
