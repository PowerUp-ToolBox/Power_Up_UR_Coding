import XCTest
@testable import PowerUp

/// Plays the shared `Tests/Fixtures/view/` tables through ViewLogic. The view
/// rules stay per OS (DESIGN v2.11 C): the Tauri app's view.js plays the same
/// tables (`rust/powerup-app/ui-tests/view-fixtures.test.js`), so both UIs
/// say the same thing (DESIGN v2.39).
final class ViewFixtureTests: XCTestCase {

    private func play<Input: Decodable, Expected: Decodable & Equatable>(
        _ fileName: String, _: Input.Type, _: Expected.Type,
        _ actual: (Input) -> Expected
    ) throws {
        let file = try TextSafetyFixtures.load(fileName, area: "view", input: Input.self, expected: Expected.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        XCTAssertFalse(file.cases.isEmpty, fileName)
        for fixtureCase in file.cases {
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual(fixtureCase.input)) {
                XCTFail(failure)
            }
        }
    }

    struct Chip: Decodable, Equatable {
        let label: String
        let help: String?
        let tint: String?
    }

    func testCostChipTable() throws {
        struct Input: Decodable { let reportsCostUSD: Bool; let totalCostUSD: Double; let totalTokens: Int }
        struct Expected: Decodable, Equatable { let label: String; let help: String }
        try play("cost-chip.json", Input.self, Expected?.self) { input in
            ViewLogic.costChip(reportsCostUSD: input.reportsCostUSD, totalCostUSD: input.totalCostUSD,
                               totalTokens: input.totalTokens)
                .map { Expected(label: $0.label, help: $0.help) }
        }
    }

    func testPermissionBannerTable() throws {
        struct Input: Decodable { let name: String; let detail: String; let isDestructive: Bool; let armed: Bool }
        struct Expected: Decodable, Equatable { let text: String; let allow: String; let legend: String }
        try play("permission-banner.json", Input.self, Expected.self) { input in
            let pending = AppState.PendingPermission(id: "req-1", name: input.name, detail: input.detail,
                                                     isDestructive: input.isDestructive, armed: input.armed)
            return Expected(text: ViewLogic.permissionBannerText(pending),
                            allow: ViewLogic.permissionAllowButtonTitle(armed: input.armed),
                            legend: ViewLogic.permissionLegend(armed: input.armed))
        }
    }

    func testEffortChipTable() throws {
        struct Input: Decodable { let effort: String }
        try play("effort-chip.json", Input.self, Chip.self) { input in
            let chip = ViewLogic.effortChip(effort: input.effort)
            return Chip(label: chip.label, help: chip.help, tint: chip.tint.rawValue)
        }
    }

    func testPermissionChipTable() throws {
        struct Input: Decodable { let controlMode: String; let permissionMode: String }
        try play("permission-chip.json", Input.self, Chip.self) { input in
            let chip = ViewLogic.permissionChip(controlMode: input.controlMode, permissionMode: input.permissionMode)
            return Chip(label: chip.label, help: chip.help, tint: chip.tint.rawValue)
        }
    }

    func testModeChipTable() throws {
        struct Input: Decodable {
            let controlMode: String; let harnessKind: String; let acpAgent: String
            let remoteTargetKind: String; let cmuxWorkspaceRef: String?; let appName: String?
        }
        try play("mode-chip.json", Input.self, Chip.self) { input in
            let chip = ViewLogic.modeChip(controlMode: input.controlMode, harnessKind: input.harnessKind,
                                          acpAgent: input.acpAgent, remoteTargetKind: input.remoteTargetKind,
                                          cmuxWorkspaceRef: input.cmuxWorkspaceRef, appName: input.appName)
            XCTAssertEqual(chip.help, chip.label, "the mode chip's tooltip is its label")
            return Chip(label: chip.label, help: nil, tint: chip.tint.rawValue)
        }
    }

    func testControllerChipTable() throws {
        struct Input: Decodable {
            let controllerName: String?; let isConnected: Bool; let isDualSense: Bool; let pinnedAwayNote: String?
        }
        struct Expected: Decodable, Equatable { let name: String; let help: String }
        try play("controller-chip.json", Input.self, Expected.self) { input in
            Expected(name: ViewLogic.controllerChipName(controllerName: input.controllerName,
                                                        isConnected: input.isConnected),
                     help: ViewLogic.controllerChipHelp(controllerName: input.controllerName,
                                                        isConnected: input.isConnected,
                                                        isDualSense: input.isDualSense,
                                                        pinnedAwayNote: input.pinnedAwayNote))
        }
    }

    func testInputMeterTable() throws {
        struct Input: Decodable { let rms: Double }
        try play("input-meter.json", Input.self, Double.self) { input in
            ViewLogic.inputMeterFraction(rms: Float(input.rms))
        }
    }

    func testMappingEditorTable() throws {
        struct Input: Decodable {
            let pictureControlIds: [String]?; let controlIds: [String]; let picked: String?; let listChosen: Bool
        }
        struct Expected: Decodable, Equatable { let mode: String; let selected: String? }
        try play("mapping-editor.json", Input.self, Expected.self) { input in
            let editor = ViewLogic.mappingEditor(pictureControlIDs: input.pictureControlIds,
                                                 controlIDs: input.controlIds, picked: input.picked,
                                                 listChosen: input.listChosen)
            return Expected(mode: editor.mode.rawValue, selected: editor.selected)
        }
    }

    func testPromptEditorTable() throws {
        struct Input: Decodable { let text: String; let canAcceptInput: Bool }
        struct Expected: Decodable, Equatable {
            let warning: String?; let canSend: Bool; let sendHelp: String; let starters: [String]
        }
        try play("prompt-editor.json", Input.self, Expected.self) { input in
            let view = ViewLogic.promptEditor(text: input.text, canAcceptInput: input.canAcceptInput)
            return Expected(warning: view.warning, canSend: view.canSend, sendHelp: view.sendHelp,
                            starters: ViewLogic.promptStarters)
        }
    }

    func testTestPressTable() throws {
        struct Input: Decodable { let phase: String; let effect: String; let mode: String?; let actionName: String? }
        try play("test-press.json", Input.self, String.self) { input in
            let effect: HoldEffect
            switch input.effect {
            case "beginCapture": effect = .beginCapture(input.mode == "draft" ? .draft : .send)
            case "endCapture": effect = .endCapture
            case "cancelCapture": effect = .cancelCapture
            // The line never reads which intent is delivered, only its name.
            case "deliver": effect = .deliver(.approve)
            default: effect = .ignore
            }
            return ViewLogic.testPressLine(phase: input.phase == "ended" ? .ended : .began, effect: effect,
                                           actionName: input.actionName)
        }
    }

    func testLastReplyCardTable() throws {
        struct Input: Decodable {
            let controlMode: String; let reply: String?; let live: String
            let working: Bool; let speaking: Bool; let ttsEnabled: Bool
        }
        struct Replay: Decodable, Equatable { let label: String; let intent: String; let enabled: Bool; let help: String }
        struct Expected: Decodable, Equatable {
            let title: String; let body: String?; let replying: Bool
            let empty: String?; let caption: String?; let replay: Replay
        }
        try play("last-reply-card.json", Input.self, Expected.self) { input in
            let card = ViewLogic.lastReplyCard(controlMode: input.controlMode, reply: input.reply, live: input.live,
                                               working: input.working, speaking: input.speaking,
                                               ttsEnabled: input.ttsEnabled)
            // The Swift button carries the Intent itself; the table names it.
            let intent: String
            switch card.replay.intent {
            case .replayLastReply: intent = "replayLastReply"
            case .stopSpeaking: intent = "stopSpeaking"
            default: intent = "other"
            }
            return Expected(title: card.title, body: card.body, replying: card.replying, empty: card.empty,
                            caption: card.caption,
                            replay: Replay(label: card.replay.label, intent: intent, enabled: card.replay.enabled,
                                           help: card.replay.help))
        }
    }
}
