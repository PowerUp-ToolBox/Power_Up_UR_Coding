import SwiftUI
import AppKit

// MARK: - MainView

/// The app's single window: a full-width top info bar, a slim Controls
/// sidebar, and the main pane — the Last reply card, the activity feed and
/// the prompt box (DESIGN v2.59, ADR 0015). There is no chat: the transcript
/// is still kept and saved, but not drawn.
///
/// Everything that changes while you play — controller battery, status, model /
/// effort / permission mode, cost — lives in the top info bar, built from small
/// subviews that each declare the environment objects they read. That is
/// deliberate: values handed down through `init` from a parent that doesn't
/// observe the same object go stale, and toolbar item closures have their own
/// refresh quirks, which is why the chips moved out of `.toolbar` and into the
/// content hierarchy.
struct MainView: View {

    @State private var showsAllButtons = false

    var body: some View {
        VStack(spacing: 0) {
            TopInfoBar()
            RemoteAXWarningBanner()
            PermissionRequestBanner()

            Rectangle()
                .fill(Theme.hairline)
                .frame(height: 1)

            HStack(spacing: 0) {
                SidebarPane(showsAllButtons: $showsAllButtons)
                    .frame(width: 240)
                Rectangle()
                    .fill(Theme.hairline)
                    .frame(width: 1)
                    .ignoresSafeArea(edges: .bottom)
                MainPane()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(AppBackground())
        .preferredColorScheme(.dark)
        .sheet(isPresented: $showsAllButtons) {
            AllButtonsSheet()
        }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                ProjectPickerButton()
            }
            ToolbarItemGroup(placement: .primaryAction) {
                InterruptButton()
                NewSessionButton()
                SettingsGearButton()
            }
        }
    }
}

// MARK: - Top info bar

/// Full-width strip under the title bar: controller, status, session chips,
/// cost. Each group is its own view with its own `@EnvironmentObject`
/// declarations so a change to any one service re-renders exactly that chip.
@MainActor
private struct TopInfoBar: View {
    var body: some View {
        HStack(spacing: 10) {
            ModeChip()
            FocusChip()
            ControllerInfoChip()
            BarStatusPill()

            Spacer(minLength: 8)

            ModelChip()
            EffortChip()
            PermissionChip()
            CostChip()
        }
        .frame(maxWidth: .infinity)
        .powerUpCard(padding: 9, cornerRadius: 13, fill: Theme.cardFill, stroke: Theme.cardStroke)
        .padding(.horizontal, 12)
        .padding(.top, 10)
        .padding(.bottom, 10)
    }
}

/// Amber warning shown directly under the top info bar when Remote Control is
/// aimed at a keystroke-injection target (Terminal/app or Frontmost) without
/// Accessibility granted — the one condition where a controller press or a
/// finished dictation would otherwise silently type nowhere. Reads
/// `RemoteControlService.axTrusted` directly so it appears and disappears the
/// instant a grant is made (or revoked) in Settings, with no user action
/// needed to refresh it. Not shown for the cmux target, which needs no
/// permission at all.
@MainActor
private struct RemoteAXWarningBanner: View {
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var remote: RemoteControlService

    private var isInjectionTarget: Bool {
        let kind = configStore.config.remoteTargetKind
        return kind == "app" || kind == "frontmost"
    }

    private var shouldShow: Bool {
        configStore.config.controlMode == "remote" && isInjectionTarget && !remote.axTrusted
    }

    var body: some View {
        if shouldShow {
            WarningBanner(text: "Remote typing needs Accessibility — use cmux or grant access in Settings → Remote")
                .padding(.horizontal, 12)
                .padding(.bottom, 10)
        }
    }
}

/// Controller name, connection dot and battery — reads `ControllerService`
/// directly so the 60-second battery poll and connect/disconnect events land
/// here without anything having to pass them down.
@MainActor
private struct ControllerInfoChip: View {
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: "gamecontroller.fill")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(controller.isConnected ? Theme.accentBright : Theme.textTertiary)

            StatusDot(color: controller.isConnected ? Theme.success : Theme.textTertiary,
                      pulsing: false,
                      size: 6)

            Text(name)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(controller.isConnected ? Theme.textPrimary : Theme.textSecondary)
                .lineLimit(1)
                .truncationMode(.tail)

            if controller.isConnected {
                BatteryGauge(level: controller.batteryLevel, isCharging: controller.isCharging)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .help(helpText)
    }

    private var name: String {
        ViewLogic.controllerChipName(controllerName: controller.controllerName,
                                     isConnected: controller.isConnected)
    }

    private var helpText: String {
        ViewLogic.controllerChipHelp(controllerName: controller.controllerName,
                                     isConnected: controller.isConnected,
                                     isDualSense: controller.isDualSense,
                                     pinnedAwayNote: ViewLogic.pinnedControllerAwayNote(
                                        connected: controller.connected,
                                        active: controller.active,
                                        pinnedID: configStore.config.controllerDeviceID))
    }
}

/// First chip in the bar: which control mode is active, and — in Remote —
/// which target the controller/voice input is currently aimed at. Reads
/// `RemoteControlService` directly so a cmux workspace refresh (used to
/// resolve "Auto") lands here live.
@MainActor
private struct ModeChip: View {
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var remote: RemoteControlService

    private var isRemote: Bool { configStore.config.controlMode == "remote" }

    var body: some View {
        let config = configStore.config
        let chip = ViewLogic.modeChip(controlMode: config.controlMode, harnessKind: config.harnessKind,
                                      acpAgent: config.acpAgent, remoteTargetKind: config.remoteTargetKind,
                                      cmuxWorkspaceRef: config.remoteCmuxWorkspace
                                        ?? remote.cmuxWorkspaces.first(where: { $0.selected })?.ref,
                                      appName: appLabel)
        SessionChip(symbol: isRemote ? "antenna.radiowaves.left.and.right" : "desktopcomputer",
                    label: chip.label,
                    tint: chip.tint.color,
                    help: chip.help)
    }

    /// The target app's running name, else its bundle id; nil when none is chosen.
    private var appLabel: String? {
        RemoteControlService.targetAppName(bundleID: configStore.config.remoteAppBundleID)
    }
}

@MainActor
private struct BarStatusPill: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        StatusPill(status: appState.status)
    }
}

/// Model chip. The label rule (explicit alias first, else what the active
/// harness reported) lives in `AppState.modelChipLabel`, where the session
/// scenarios pin it. `configStore` is still observed so a Cycle Model press
/// redraws the chip instantly.
@MainActor
private struct ModelChip: View {
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var appState: AppState

    var body: some View {
        let label = appState.modelChipLabel
        SessionChip(symbol: "cpu", label: label, help: "Model: \(label)")
    }
}

@MainActor
private struct EffortChip: View {
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        let chip = ViewLogic.effortChip(effort: configStore.config.effort)
        SessionChip(symbol: "gauge", label: chip.label, tint: chip.tint.color, help: chip.help)
    }
}

/// Permission mode is only known when PowerUp runs the session itself — in
/// Remote mode the cycle-permission-mode button still fires (Shift+Tab into
/// the target), but PowerUp has no way to read back what mode that left the
/// session in, so the chip is honest about it rather than showing a stale guess.
@MainActor
private struct PermissionChip: View {
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        let chip = ViewLogic.permissionChip(controlMode: configStore.config.controlMode,
                                            permissionMode: configStore.config.permissionMode)
        SessionChip(symbol: "hand.raised.fill", label: chip.label, tint: chip.tint.color, help: chip.help)
    }
}

/// Dollars when the harness reports them (built-in Claude), token count when
/// only usage is known (the Claude ACP bridge), hidden when the harness
/// reports nothing (opencode) — never a misleading $0.00 (issue #12). The
/// rule and the text live in `ViewLogic.costChip`.
@MainActor
private struct CostChip: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var claude: ClaudeService     // re-render driver

    var body: some View {
        if let chip = ViewLogic.costChip(reportsCostUSD: appState.harness.reportsCostUSD,
                                         totalCostUSD: appState.harness.totalCostUSD,
                                         totalTokens: appState.harness.totalTokens) {
            SessionChip(symbol: "sum",
                        label: chip.label,
                        tint: Theme.textSecondary,
                        help: chip.help)
        }
    }
}

/// Shown only in remote mode with a session focus set: which session's
/// replies are being spoken and shown on the Last reply card (everything else
/// still logs to the transcript file).
@MainActor
private struct FocusChip: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        if let label = appState.remoteFocusLabel {
            SessionChip(symbol: "scope",
                        label: label,
                        tint: Theme.amber,
                        help: "Read-back focus: only \(label) is spoken — Cycle Session Focus to change")
        }
    }
}

/// Prominent banner while a harness permission request awaits ✕ / ○ — the
/// moment the app most needs the user's eyes (or ears; it was announced too).
@MainActor
private struct PermissionRequestBanner: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        if let pending = appState.pendingPermission {
            HStack(spacing: 8) {
                Image(systemName: pending.isDestructive ? "exclamationmark.octagon.fill" : "hand.raised.fill")
                    .foregroundStyle(pending.isDestructive ? Theme.danger : Theme.amber)
                Text(ViewLogic.permissionBannerText(pending))
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                Spacer()
                Text(ViewLogic.permissionLegend(armed: pending.armed))
                    .font(Theme.monoSmall)
                    .foregroundStyle(Theme.textSecondary)

                // Mouse path, so a tool approval never requires a controller.
                // Same intents as ✕/○ — a destructive request still takes two
                // Allow clicks (arm, then confirm).
                Button(ViewLogic.permissionAllowButtonTitle(armed: pending.armed)) {
                    appState.answerPendingPermission(allow: true)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .tint(pending.isDestructive ? Theme.danger : Theme.amber)

                Button("Deny") {
                    appState.answerPendingPermission(allow: false)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill((pending.isDestructive ? Theme.danger : Theme.amber).opacity(0.12))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke((pending.isDestructive ? Theme.danger : Theme.amber).opacity(0.4), lineWidth: 1)
            )
            .padding(.horizontal, 12)
            .padding(.bottom, 10)
        }
    }
}

// MARK: - Toolbar pieces

@MainActor
private struct ProjectPickerButton: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        Button {
            appState.chooseProjectDirectory()
        } label: {
            HStack(spacing: 6) {
                Image(systemName: hasProject ? "folder.fill" : "folder.badge.plus")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(hasProject ? Theme.accentBright : Theme.amber)
                Text(folderName)
                    .font(.system(size: 12, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(Theme.textTertiary)
            }
            .frame(maxWidth: 220)
        }
        .help(configStore.config.projectDir ?? "Choose the folder Claude Code should work in")
    }

    private var hasProject: Bool { configStore.config.projectDir != nil }

    private var folderName: String {
        guard let path = configStore.config.projectDir, !path.isEmpty else {
            return "Choose Project Folder…"
        }
        let name = URL(fileURLWithPath: path).lastPathComponent
        return name.isEmpty ? path : name
    }
}

@MainActor
private struct InterruptButton: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var claude: ClaudeService
    @EnvironmentObject private var configStore: ConfigStore

    /// In remote mode `claude.state` is always `.stopped` (no process of ours
    /// runs), so it can't gate the button: `remoteTurnActive` marks a turn in
    /// flight, and the button stays enabled even when idle — Escape is harmless
    /// at an idle prompt, and it's the window's only interrupt affordance there.
    private var isRemote: Bool { configStore.config.controlMode == "remote" }

    var body: some View {
        let engaged = claude.state == .working || (isRemote && appState.remoteTurnActive)
        Group {
            if engaged {
                Button { appState.interruptClaude() } label: {
                    Label("Interrupt", systemImage: "stop.fill")
                }
                .buttonStyle(.borderedProminent)
                .tint(Theme.danger)
            } else {
                Button { appState.interruptClaude() } label: {
                    Label("Interrupt", systemImage: "stop.fill")
                }
                .buttonStyle(.bordered)
                .disabled(!isRemote)
            }
        }
        .help(isRemote ? "Send Escape to the remote session to stop its current turn"
                       : "Stop what Claude is doing right now")
    }
}

@MainActor
private struct NewSessionButton: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        Button {
            appState.newSession()
        } label: {
            Label("New Session", systemImage: "plus.bubble")
        }
        .buttonStyle(.bordered)
        .help("Start a fresh Claude session with an empty context")
    }
}

@MainActor
private struct SettingsGearButton: View {
    /// A plain Button routed through `AppState.openSettingsWindow()` instead
    /// of `SettingsLink`: on macOS 26, SettingsLink's internal scene-open
    /// action silently does nothing in macOS 14 SDK builds — the click lands
    /// but Settings never appears (and `openSettings` doesn't exist in the
    /// 14.2 SDK). DESIGN's MainView spec explicitly allows a fallback
    /// mechanism; the working one is firing the app menu's own Settings…
    /// item, which is what openSettingsWindow does.
    @EnvironmentObject private var appState: AppState

    var body: some View {
        Button {
            appState.openSettingsWindow()
        } label: {
            Label("Settings", systemImage: "gearshape.fill")
        }
        .help("Open PowerUp settings")
    }
}

// MARK: - Sidebar

@MainActor
private struct SidebarPane: View {
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var configStore: ConfigStore
    @Binding var showsAllButtons: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                ControlsCard(showsAllButtons: $showsAllButtons)

                KeyboardHintsCard()

                if !controller.isConnected {
                    if let note = ViewLogic.pinnedControllerAwayNote(connected: controller.connected,
                                                                     active: controller.active,
                                                                     pinnedID: configStore.config.controllerDeviceID) {
                        PinnedControllerAwayCard(note: note)
                    } else {
                        PairingHintCard()
                    }
                }

                Spacer(minLength: 0)
            }
            .padding(12)
        }
        .scrollIndicators(.hidden)
        .background(Color.black.opacity(0.22))
    }
}

/// The six "core controls", derived live from the mapping by reverse lookup.
private struct ControlHint: Identifiable {
    let label: String
    let controls: [ControlDescriptor]
    var id: String { label }
}

/// Slim sidebar card: only the handful of actions you actually reach for while
/// working, each shown with the glyph(s) of whatever button(s) currently map to
/// it. A row disappears entirely when nothing is mapped to its action.
@MainActor
private struct ControlsCard: View {
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @Binding var showsAllButtons: Bool

    /// Order is fixed and meaningful: dictate → send → talk, then the three
    /// session cycles.
    private static let order: [(action: Action, label: String)] = [
        (.pushToTalkDraft, "Dictate to prompt box (hold)"),
        (.sendDraft, "Send prompt box"),
        (.pushToTalk, "Talk to Claude (hold)"),
        (.cycleModel, "Change model"),
        (.cycleEffort, "Change effort"),
        (.cyclePermissionMode, "Change permission mode")
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionLabel(text: "Controls", symbol: "gamecontroller.fill")

            if hints.isEmpty {
                Text("None of the main actions are mapped yet. Open Settings → Buttons to assign them.")
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.textTertiary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(hints) { hint in
                        ControlHintRow(controls: hint.controls, profileID: profile.id, label: hint.label)
                    }
                }
            }

            Rectangle()
                .fill(Theme.hairline)
                .frame(height: 1)

            allButtonsButton
        }
        .powerUpCard(padding: 12)
    }

    private var allButtonsButton: some View {
        Button {
            showsAllButtons = true
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "list.bullet.rectangle")
                    .font(.system(size: 10, weight: .semibold))
                Text("All Buttons…")
                    .font(.system(size: 11.5, weight: .medium))
                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.system(size: 8, weight: .bold))
            }
            .foregroundStyle(Theme.accentBright)
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(Theme.accent.opacity(0.13))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(Theme.accent.opacity(0.28), lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
        }
        .buttonStyle(.plain)
        .help("See every controller button and what it does")
    }

    /// The controller in the slot's profile; the DualSense when it is empty.
    private var profile: DeviceProfile { DeviceProfile.shown(forProfileID: controller.active?.profileID) }

    /// Reverse lookup over the profile's controls, against the mapping its
    /// presses resolve to: several controls may share one action, and their
    /// glyphs are joined into a single row.
    private var hints: [ControlHint] {
        let mapping = configStore.config.effectiveMapping(forProfile: profile.id)
        return Self.order.compactMap { entry in
            let controls = profile.controls.filter { mapping[$0.id] == entry.action }
            guard !controls.isEmpty else { return nil }
            return ControlHint(label: entry.label, controls: controls)
        }
    }
}

/// The activity feed (DESIGN v2.57): what the last presses did and where they
/// went, newest first, the remote hook statuses, and errors made outside a
/// press (DESIGN v2.59 F). Kept only while PowerUp runs. Status lines are
/// dimmer, failures amber; each line wraps to two. Since v2.59 it sits in the
/// main pane, always open, and its lines scroll in the room left.
@MainActor
private struct ActivityCard: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionLabel(text: "Activity", symbol: "clock.arrow.circlepath")

            if appState.activity.isEmpty {
                Text("Press a button to see what it does.")
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.textTertiary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(appState.activity) { entry in
                            Text(entry.line)
                                .font(.system(size: 11.5))
                                .foregroundStyle(color(for: entry.kind))
                                .lineLimit(2)
                                .truncationMode(.tail)
                                .fixedSize(horizontal: false, vertical: true)
                                .textSelection(.enabled)
                                .help(entry.line)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                }
                .scrollIndicators(.automatic)
                .frame(maxHeight: .infinity, alignment: .top)
            }

            Text("The last \(CoreBridge.activityLimit) things PowerUp did, kept only while it runs.")
                .font(.system(size: 10))
                .foregroundStyle(Theme.textTertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .powerUpCard(padding: 12)
    }

    private func color(for kind: CoreBridge.ActivityEntry.Kind) -> Color {
        switch kind {
        case .press: return Theme.textSecondary
        case .status: return Theme.textTertiary
        case .failure: return Theme.amber
        }
    }
}

/// Slim card under the controls: the keyboard covers the whole loop too, so
/// the app is fully usable with no controller connected (or a broken button).
private struct KeyboardHintsCard: View {

    private static let rows: [(keys: String, label: String)] = [
        ("⌘D", "Dictate to prompt box (press again to stop)"),
        ("⇧⌘D", "Talk to Claude (sends when stopped)"),
        ("⌘↩", "Send prompt box"),
        ("⌘N", "New session")
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionLabel(text: "Keyboard", symbol: "keyboard")

            VStack(alignment: .leading, spacing: 5) {
                ForEach(Self.rows, id: \.keys) { row in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(row.keys)
                            .font(Theme.monoSmall)
                            .foregroundStyle(Theme.accentBright)
                            .frame(width: 34, alignment: .leading)
                        Text(row.label)
                            .font(.system(size: 11))
                            .foregroundStyle(Theme.textSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        .powerUpCard(padding: 12)
    }
}

// MARK: - Main pane

/// The main pane (DESIGN v2.59 A): the Last reply card — or, in built-in mode
/// with no project folder, the call to choose one — then the activity feed,
/// then the prompt box.
@MainActor
private struct MainPane: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    /// Remote mode needs no project folder — PowerUp runs no session of its
    /// own there, and the card shows the hook read-back the mode exists for.
    private var isRemote: Bool { configStore.config.controlMode == "remote" }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                if configStore.config.projectDir == nil && !isRemote {
                    NoProjectCard { appState.chooseProjectDirectory() }
                        .frame(maxWidth: .infinity)
                } else {
                    LastReplyCardView()
                }
                ActivityCard()
            }
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)

            Rectangle()
                .fill(Theme.hairline)
                .frame(height: 1)

            PromptBoxBar()
        }
    }
}

/// The Last reply card (DESIGN v2.59 B): exactly what Replay Last Reply would
/// speak, or the live text while a built-in turn streams, with a Replay/Stop
/// button that sends the same intents as the pad's buttons. The rule is
/// `ViewLogic.lastReplyCard`, shared with the Tauri window through
/// view/last-reply-card.json. The body scrolls past about 200pt.
@MainActor
private struct LastReplyCardView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    @State private var bodyHeight: CGFloat = 0

    private static let maxBodyHeight: CGFloat = 200

    var body: some View {
        let config = configStore.config
        let card = ViewLogic.lastReplyCard(controlMode: config.controlMode,
                                           reply: appState.lastAssistantReply,
                                           live: appState.liveAssistantText,
                                           working: appState.status == .thinking,
                                           speaking: appState.status == .speaking,
                                           ttsEnabled: config.ttsEnabled)
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 8) {
                SectionLabel(text: card.title, symbol: card.replying ? "ellipsis.bubble" : "text.bubble")
                Button {
                    appState.handle(card.replay.intent)
                } label: {
                    Label(card.replay.label,
                          systemImage: card.replay.intent == .stopSpeaking ? "stop.fill" : "speaker.wave.2.fill")
                        .font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(!card.replay.enabled)
                .help(card.replay.help)
            }

            if let text = card.body {
                ScrollView {
                    ReplyText(text: text)
                        .background(GeometryReader { proxy in
                            Color.clear.preference(key: ReplyHeightKey.self, value: proxy.size.height)
                        })
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: min(max(bodyHeight, 16), Self.maxBodyHeight))
                .onPreferenceChange(ReplyHeightKey.self) { bodyHeight = $0 }
                .opacity(card.replying ? 0.85 : 1)
            } else if let empty = card.empty {
                Text(empty)
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if let caption = card.caption {
                Text(caption)
                    .font(.system(size: 10))
                    .foregroundStyle(Theme.textTertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .powerUpCard(padding: 12)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(card.title)
    }
}

/// The reply text's own height, so a short reply's card stays short and a
/// long one scrolls inside its cap.
private struct ReplyHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

// MARK: - Prompt box

/// The prompt box (DESIGN v2.59 A): the mic, a field of one to three lines and
/// Send. Dictation lands here for review, and Send Prompt Box sends it. It is
/// not a chat composer: nothing it sends is drawn in the window.
@MainActor
private struct PromptBoxBar: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var speech: SpeechService

    @FocusState private var isFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if appState.isPTTActive {
                PTTTranscriptBanner(partialTranscript: speech.partialTranscript,
                                    isDraft: appState.isDraftDictation,
                                    isRemoteDraft: appState.draftDictationTargetsRemote,
                                    recognitionLanguage: recognitionLanguageWarning)
            }

            HStack(alignment: .center, spacing: 12) {
                micButton
                inputField
                sendButton
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Color.black.opacity(0.25))
        .animation(.easeInOut(duration: 0.2), value: appState.isPTTActive)
    }

    /// Non-nil (a display name) when speech recognition is set to a
    /// non-English language — the #1 cause of "my dictation is garbage"
    /// reports is a locale that doesn't match what the user speaks, so it's
    /// surfaced right in the listening banner.
    private var recognitionLanguageWarning: String? {
        let localeID = configStore.config.localeID
        guard !localeID.lowercased().hasPrefix("en") else { return nil }
        return Locale.current.localizedString(forIdentifier: localeID) ?? localeID
    }

    /// The mic is a real button, not just an indicator: a click starts
    /// dictation into the prompt box and the next click stops it — the whole
    /// voice loop works with no controller at all (⌘D does the same from the
    /// keyboard). A click while any capture is active stops that capture,
    /// whichever input started it.
    private var micButton: some View {
        Button {
            appState.toggleVoiceCapture(.draft)
        } label: {
            PTTIndicator(isActive: appState.isPTTActive,
                         isDraft: appState.isDraftDictation,
                         isRemoteDraft: appState.draftDictationTargetsRemote,
                         isRemoteMode: isRemote,
                         partialTranscript: speech.partialTranscript,
                         hint: ViewLogic.pushToTalkHint(config: configStore.config,
                                                        activeProfileID: controller.active?.profileID))
        }
        .buttonStyle(.plain)
        // The gate must never block the STOP half of the toggle: a capture can
        // be active while canCompose is false (a controller hold with no
        // project folder; a mode flip mid-recording), and this click is then
        // its only mouse affordance. toggleVoiceCapture's own guard already
        // refuses disallowed *starts*.
        .disabled(!canCompose && !appState.isPTTActive)
        .opacity(canCompose || appState.isPTTActive ? 1 : 0.6)
    }

    /// Bound to `AppState.draftText` (not a local `@State`) so dictation from the
    /// controller writes into the very same box the keyboard does.
    private var inputField: some View {
        TextField(placeholder, text: $appState.draftText, axis: .vertical)
            .textFieldStyle(.plain)
            .font(.system(size: 13))
            .foregroundStyle(Theme.textPrimary)
            .lineLimit(1...3)
            .focused($isFocused)
            .onSubmit(send)
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .fill(Theme.cardFillRaised)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(isFocused ? Theme.accent.opacity(0.55) : Theme.cardStroke,
                                  lineWidth: 1)
            )
            .disabled(!canCompose)
            .opacity(canCompose ? 1 : 0.6)
    }

    private var sendButton: some View {
        Button(action: send) {
            Image(systemName: "arrow.up")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(canSend ? Color.white : Theme.textTertiary)
                .frame(width: 36, height: 36)
                .background(
                    Circle().fill(canSend
                                  ? AnyShapeStyle(Theme.accentGradient)
                                  : AnyShapeStyle(Theme.cardFillRaised))
                )
                .overlay(Circle().strokeBorder(Theme.cardStroke, lineWidth: canSend ? 0 : 1))
                .shadow(color: canSend ? Theme.accent.opacity(0.45) : .clear, radius: 10, y: 2)
        }
        .buttonStyle(.plain)
        .disabled(!canSend)
        .keyboardShortcut(.return, modifiers: [.command])
        .help("Send to Claude (⌘↩)")
    }

    private var hasProject: Bool { configStore.config.projectDir != nil }

    /// In remote mode input goes to somebody else's session — no project folder
    /// is needed (or used), so the prompt box must not be held hostage to one.
    private var isRemote: Bool { configStore.config.controlMode == "remote" }

    private var canCompose: Bool { hasProject || isRemote }

    private var canSend: Bool {
        canCompose && !appState.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var placeholder: String {
        if isRemote { return "Message the remote Claude session…" }
        return hasProject ? "Message Claude…" : "Choose a project folder to start"
    }

    /// Typed text and dictated text leave through the same door: `sendDraft()`
    /// (which is also what the `.sendDraft` controller action calls).
    private func send() {
        guard canCompose else { return }
        appState.sendDraft()
    }
}

extension ViewLogic.ChipTint {
    var color: Color {
        switch self {
        case .success: return Theme.success
        case .violet: return Theme.violet
        case .amber: return Theme.amber
        case .danger: return Theme.danger
        case .tertiary: return Theme.textTertiary
        case .secondary: return Theme.textSecondary
        }
    }
}

// MARK: - The Device first window (DESIGN v2.72 A, ADR 0019)

/// The mode chip's label and help (where input goes), shared by the status
/// line and Quick switches. The cmux workspace resolves "Auto" live.
@MainActor
enum ModeTarget {
    static func chip(config: AppConfig, remote: RemoteControlService) -> ViewLogic.SessionChipText {
        ViewLogic.modeChip(controlMode: config.controlMode, harnessKind: config.harnessKind,
                           acpAgent: config.acpAgent, remoteTargetKind: config.remoteTargetKind,
                           cmuxWorkspaceRef: config.remoteCmuxWorkspace
                               ?? remote.cmuxWorkspaces.first(where: { $0.selected })?.ref,
                           appName: RemoteControlService.targetAppName(bundleID: config.remoteAppBundleID))
    }
}

/// The status header: the status dot, word and line on the left, the
/// device chips on the right. Each part is its own view with its own
/// environment objects (v1.3 C).
@MainActor
struct StatusHeader: View {
    @ObservedObject var editor: ButtonsEditorState

    var body: some View {
        HStack(alignment: .center, spacing: 16) {
            HeaderStatus()
                .layoutPriority(1)
            Spacer(minLength: 12)
            DeviceChipsBar(editor: editor)
        }
        .padding(.leading, Theme.Space.trafficLights)
        .padding(.trailing, Theme.Space.headerHorizontal)
        .padding(.vertical, Theme.Space.headerVertical)
        .frame(maxWidth: .infinity)
        .background(Theme.window)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Theme.divider).frame(height: 1)
        }
    }
}

/// "● Ready  DualSense · 80% → Remote · cmux": the status line (v2.72 A.1).
/// The controller part's tooltip is the controller chip's help; the
/// target's is the mode chip's.
@MainActor
private struct HeaderStatus: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var remote: RemoteControlService

    private static func name(_ status: AppStatus) -> String {
        switch status {
        case .noController: return "noController"
        case .idle: return "idle"
        case .listening: return "listening"
        case .thinking: return "thinking"
        case .speaking: return "speaking"
        }
    }

    var body: some View {
        let mode = ModeTarget.chip(config: configStore.config, remote: remote)
        let status = ViewLogic.statusLine(
            status: Self.name(appState.status), controllerName: controller.controllerName,
            isConnected: controller.isConnected, isDualSense: controller.isDualSense,
            pinnedAwayNote: ViewLogic.pinnedControllerAwayNote(connected: controller.connected,
                                                               active: controller.active,
                                                               pinnedID: configStore.config.controllerDeviceID),
            battery: ViewLogic.BatteryReading(level: controller.batteryLevel.map(Double.init),
                                              charging: controller.isCharging, wired: false),
            target: mode.label, permissionPending: appState.pendingPermission != nil)
        let suffix = " → \(mode.label)"
        let device = status.line.hasSuffix(suffix) ? String(status.line.dropLast(suffix.count)) : status.line
        HStack(spacing: 10) {
            StateDot(state: status.dot, size: 10)
            Text(appState.status.label)
                .font(Theme.Fonts.body.weight(.semibold))
                .foregroundStyle(Theme.text)
                .lineLimit(1)
                .fixedSize()
            HStack(spacing: 0) {
                Text(device).help(status.help)
                Text(suffix).help(mode.help)
            }
            .font(Theme.Fonts.control)
            .foregroundStyle(Theme.textSecondary)
            .lineLimit(1)
            .truncationMode(.tail)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(appState.status.label). \(status.line)")
        .accessibilityHint(status.help)
    }
}

/// The session strip (v2.72 A.2): the project chip, then the focus,
/// model, effort, permission and cost chips, each its own view.
@MainActor
struct SessionStrip: View {
    var body: some View {
        HStack(spacing: 8) {
            ProjectChip()
            FocusChip()
            ModelChip()
            EffortChip()
            PermissionChip()
            CostChip()
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Theme.Space.headerHorizontal)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity)
        .background(Theme.window)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Theme.divider).frame(height: 1)
        }
    }
}

/// The project chip opens the folder picker in one click; with no folder
/// it is amber and reads "Choose Project Folder…", in both modes.
@MainActor
private struct ProjectChip: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        let path = configStore.config.projectDir
        let has = path != nil
        Button { appState.chooseProjectDirectory() } label: {
            HStack(spacing: 6) {
                Image(systemName: has ? "folder.fill" : "folder.badge.plus")
                    .font(.system(size: 11, weight: .semibold))
                Text(folderName(path))
                    .font(Theme.Fonts.caption.weight(.medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(has ? Theme.textSecondary : Theme.warnText)
            }
            .foregroundStyle(has ? Theme.text : Theme.warnText)
            .padding(.horizontal, 10)
            .frame(minHeight: 28)
            .frame(maxWidth: 240)
            .background(Capsule(style: .continuous).fill(has ? Theme.card : Theme.warnBackground))
            .overlay(Capsule(style: .continuous)
                .strokeBorder(has ? Theme.controlBorder : Theme.warnBorder, lineWidth: 1))
            .contentShape(Capsule(style: .continuous))
            .powerUpHover(cornerRadius: 14)
            .powerUpFocusRing(cornerRadius: 14)
        }
        .buttonStyle(.plain)
        .fixedSize()
        .help(path ?? "Choose the folder Claude Code should work in")
    }

    private func folderName(_ path: String?) -> String {
        guard let path, !path.isEmpty else { return "Choose Project Folder…" }
        let name = URL(fileURLWithPath: path).lastPathComponent
        return name.isEmpty ? path : name
    }
}

/// The permission request waiting for ✕ / ○, in the warning style; a
/// destructive one has a listening-red border (v2.72 A.3). While a drawer
/// is open it shows in the drawer's head, not here (F.4).
@MainActor
struct PermissionBanner: View {
    /// The copy in the drawer's head; the window's copy hides then.
    var inDrawer = false
    @EnvironmentObject private var appState: AppState

    var body: some View {
        if let pending = appState.pendingPermission, inDrawer == (appState.shownSection != nil) {
            HStack(spacing: 10) {
                Image(systemName: pending.isDestructive ? "exclamationmark.octagon.fill" : "hand.raised.fill")
                    .foregroundStyle(pending.isDestructive ? Theme.statusListening : Theme.warnText)
                    .accessibilityHidden(true)
                Text(ViewLogic.permissionBannerText(pending))
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.warnText)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(ViewLogic.permissionLegend(armed: pending.armed))
                    .font(Theme.Fonts.mono)
                    .foregroundStyle(Theme.textMuted)
                // Mouse path, so a tool approval never requires a controller.
                // Same intents as ✕/○ — a destructive request still takes two
                // Allow clicks (arm, then confirm).
                Button(ViewLogic.permissionAllowButtonTitle(armed: pending.armed)) {
                    appState.answerPendingPermission(allow: true)
                }
                .buttonStyle(.powerUp(pending.isDestructive ? .danger : .primary, small: true))
                Button("Deny") {
                    appState.answerPendingPermission(allow: false)
                }
                .buttonStyle(.powerUp(.secondary, small: true))
            }
            .padding(.vertical, 8)
            .padding(.horizontal, 14)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous)
                .fill(Theme.warnBackground))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous)
                .strokeBorder(pending.isDestructive ? Theme.statusListening : Theme.warnBorder, lineWidth: 1))
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Permission request")
        }
    }
}

/// Remote typing into an app needs Accessibility: the warning, with a
/// button to Where Input Goes (v2.72 A.3). Reads `axTrusted` directly so
/// it goes the moment access is granted. Never for the cmux target.
@MainActor
struct RemoteAccessBanner: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var remote: RemoteControlService

    private var shouldShow: Bool {
        let kind = configStore.config.remoteTargetKind
        return configStore.config.controlMode == "remote" && (kind == "app" || kind == "frontmost")
            && !remote.axTrusted
    }

    var body: some View {
        if shouldShow {
            WarnBox("Remote typing needs Accessibility — use cmux or grant access in Settings → Where Input Goes") {
                Button("Open Where Input Goes") { appState.openSettings(.input) }
                    .buttonStyle(.powerUp(.secondary, small: true))
            }
        }
    }
}

/// The banners under the strip, full width.
@MainActor
struct MainBanners: View {
    var body: some View {
        VStack(spacing: 8) {
            RemoteAccessBanner()
            PermissionBanner()
        }
        .padding(.horizontal, Theme.Space.headerHorizontal)
        .padding(.top, 10)
    }
}

/// The two columns (v2.72 A.4): the picture column at up to 582 and the
/// aside at 300–380, 28 apart, centred in at most 1180, scrolling; below
/// 958 wide the aside stacks under the picture.
@MainActor
struct MainGrid: View {
    @ObservedObject var editor: ButtonsEditorState

    static let stackBelow: CGFloat = 958

    var body: some View {
        GeometryReader { geometry in
            ScrollView {
                let available = min(geometry.size.width, 1180) - 2 * Theme.Space.main
                Group {
                    if geometry.size.width >= Self.stackBelow {
                        let aside = min(380, max(300, available - Theme.Space.columns - 582))
                        let picture = min(582, available - Theme.Space.columns - aside)
                        HStack(alignment: .top, spacing: Theme.Space.columns) {
                            PictureColumn(editor: editor).frame(width: picture)
                            Aside(editor: editor).frame(width: aside)
                        }
                    } else {
                        VStack(alignment: .leading, spacing: Theme.Space.columns) {
                            PictureColumn(editor: editor).frame(maxWidth: 582)
                            Aside(editor: editor).frame(maxWidth: 582)
                        }
                    }
                }
                .padding(Theme.Space.main)
                .frame(maxWidth: .infinity)
            }
            .scrollIndicators(.automatic)
        }
    }
}

/// The aside, in order: the Selected button card, Quick switches, the
/// Last reply card (or the project call to action) and the activity feed.
@MainActor
private struct Aside: View {
    @ObservedObject var editor: ButtonsEditorState

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.aside) {
            ButtonEditorCard(editor: editor)
            QuickSwitchesCard()
            ReplyOrProjectCard()
            ActivityCard()
        }
    }
}

/// Quick switches (v2.72 D): spoken replies, the light bar and haptics —
/// the same keys as the Voice and Feedback drawers — and where presses go.
@MainActor
private struct QuickSwitchesCard: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var remote: RemoteControlService

    var body: some View {
        let mode = ModeTarget.chip(config: configStore.config, remote: remote)
        VStack(alignment: .leading, spacing: 0) {
            row {
                Toggle(isOn: $configStore.config.ttsEnabled) { label("Speak Claude's replies") }
                    .toggleStyle(.powerUpSwitch)
            }
            RowDivider()
            row { LightBarToggle(showsReason: false) }
            RowDivider()
            row {
                Toggle(isOn: $configStore.config.hapticsEnabled) { label("Haptic feedback") }
                    .toggleStyle(.powerUpSwitch)
            }
            RowDivider()
            Button { appState.openSettings(.input) } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Presses go to")
                            .font(Theme.Fonts.caption)
                            .foregroundStyle(Theme.textSecondary)
                        Text("\(mode.label) ›")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(Theme.text)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, Theme.Space.rowVertical)
                .padding(.horizontal, Theme.Space.rowHorizontal)
                .contentShape(Rectangle())
                .powerUpHover(cornerRadius: 0)
            }
            .buttonStyle(.plain)
            .help("Open Where Input Goes")
            .accessibilityLabel("Presses go to \(mode.label)")
            .accessibilityHint("Opens Where Input Goes")
        }
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous).fill(Theme.card))
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
            .strokeBorder(Theme.cardBorder, lineWidth: 1))
    }

    private func row<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        content()
            .padding(.vertical, 10)
            .padding(.horizontal, Theme.Space.rowHorizontal)
    }

    private func label(_ text: String) -> some View {
        Text(text)
            .font(Theme.Fonts.controlMedium)
            .foregroundStyle(Theme.text)
    }
}

/// The Last reply card, or — in built-in mode with no project folder — the
/// call to choose one (v2.59 A, kept in the aside by v2.72 A.4).
@MainActor
private struct ReplyOrProjectCard: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    var body: some View {
        if configStore.config.projectDir == nil && configStore.config.controlMode != "remote" {
            NoProjectCard { appState.chooseProjectDirectory() }
        } else {
            LastReplyCardView()
        }
    }
}
