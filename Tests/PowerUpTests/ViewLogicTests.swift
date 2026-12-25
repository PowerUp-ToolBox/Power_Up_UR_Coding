import XCTest
@testable import PowerUp

/// Table-driven tests for the product rules that used to live inside SwiftUI
/// views (#126): the push-to-talk hint chooser, the empty-transcript prompt,
/// the controller info chip text, the permission banner labels and the cost
/// chip visibility rule. Each table row is input state in, string (or nil)
/// out, with a reason that is printed when the row fails.
///
/// These are plain XCTest (epic #94): every UI reimplements them, so the
/// Rust core replays none of them. The header chips and the permission
/// banner are also in the shared `Tests/Fixtures/view/` tables, which the
/// Tauri app plays too (ViewFixtureTests, DESIGN v2.39).
final class ViewLogicTests: XCTestCase {

    // MARK: - Push-to-talk hint chooser

    func testPushToTalkButtonNameTable() {
        struct Row { let name: String; let mapping: [ControllerButton: Action]; let expected: String?; let reason: String }
        let rows: [Row] = [
            Row(name: "empty mapping",
                mapping: [:], expected: nil,
                reason: "Nothing mapped to push-to-talk, so the UI must not name a button."),
            Row(name: "only unrelated actions",
                mapping: [.cross: .approve, .circle: .reject, .r1: .sendPrompt("hi")], expected: nil,
                reason: "Only push-to-talk and dictate-to-draft count as a hint."),
            Row(name: "factory default R2",
                mapping: AppConfig.defaultMapping(), expected: "R2 Trigger",
                reason: "The shipped mapping holds R2 for push-to-talk."),
            Row(name: "remapped to Square",
                mapping: [.square: .pushToTalk], expected: "Square (□)",
                reason: "A remap must be reflected so the UI never names the wrong button (story 10)."),
            Row(name: "draft-only mapping falls back",
                mapping: [.l2: .pushToTalkDraft], expected: "L2 Trigger",
                reason: "A person who only mapped dictate-to-draft still gets a hint instead of none."),
            Row(name: "push-to-talk beats an earlier draft button",
                mapping: [.cross: .pushToTalkDraft, .r2: .pushToTalk], expected: "R2 Trigger",
                reason: "Push-to-talk wins over draft even when the draft button comes first in button order."),
            Row(name: "two push-to-talk buttons pick the first in button order",
                mapping: [.r2: .pushToTalk, .cross: .pushToTalk], expected: "Cross (✕)",
                reason: "Ties are broken by ControllerButton.allCases order, not by dictionary order."),
            Row(name: "two draft buttons pick the first in button order",
                mapping: [.ps: .pushToTalkDraft, .dpadUp: .pushToTalkDraft], expected: "D-Pad Up",
                reason: "The draft fallback uses the same button order."),
            Row(name: "none action is not a hint",
                mapping: [.r2: .none], expected: nil,
                reason: "An explicitly unmapped button is not a push-to-talk button."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.pushToTalkButtonName(in: row.mapping), row.expected,
                           "\(row.name): \(row.reason)")
        }
    }

    // MARK: - Controller info chip

    func testControllerChipNameTable() {
        struct Row { let name: String; let controllerName: String?; let connected: Bool; let expected: String; let reason: String }
        let rows: [Row] = [
            Row(name: "nothing connected", controllerName: nil, connected: false,
                expected: "No controller", reason: "The resting chip says plainly that no pad is there."),
            Row(name: "connected without a vendor name", controllerName: nil, connected: true,
                expected: "Controller", reason: "A pad with no vendor name still reads as connected."),
            Row(name: "connected with an empty vendor name", controllerName: "", connected: true,
                expected: "Controller", reason: "An empty name is treated like a missing one."),
            Row(name: "connected DualSense", controllerName: "DualSense Wireless Controller", connected: true,
                expected: "DualSense Wireless Controller", reason: "The vendor name is shown as-is."),
            Row(name: "stale name while disconnected", controllerName: "Xbox Wireless Controller", connected: false,
                expected: "Xbox Wireless Controller",
                reason: "Current behavior: a non-empty name wins even when disconnected (ControllerService clears it on disconnect)."),
            Row(name: "empty name while disconnected", controllerName: "", connected: false,
                expected: "No controller", reason: "An empty name falls back to the disconnected wording."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.controllerChipName(controllerName: row.controllerName,
                                                        isConnected: row.connected),
                           row.expected, "\(row.name): \(row.reason)")
        }
    }

    func testControllerChipHelpTable() {
        struct Row { let name: String; let controllerName: String?; let connected: Bool; let dualSense: Bool; let expected: String; let reason: String }
        let pairing = "No controller connected — pair one in Settings → Devices"
        let rows: [Row] = [
            Row(name: "nothing connected", controllerName: nil, connected: false, dualSense: false,
                expected: pairing, reason: "Disconnected help points at Settings → Devices, where pairing is (DESIGN v2.72)."),
            Row(name: "disconnected beats a stale name", controllerName: "DualSense Wireless Controller",
                connected: false, dualSense: true,
                expected: pairing, reason: "Help text checks the connection first, unlike the chip name."),
            Row(name: "connected DualSense", controllerName: "DualSense Wireless Controller",
                connected: true, dualSense: true,
                expected: "DualSense Wireless Controller (DualSense)", reason: "A DualSense is labeled as such."),
            Row(name: "connected other pad", controllerName: "Xbox Wireless Controller",
                connected: true, dualSense: false,
                expected: "Xbox Wireless Controller", reason: "Other pads show just their name."),
            Row(name: "connected DualSense without a name", controllerName: nil,
                connected: true, dualSense: true,
                expected: "Controller (DualSense)", reason: "The fallback name is used in the help text too."),
            Row(name: "connected other pad without a name", controllerName: "",
                connected: true, dualSense: false,
                expected: "Controller", reason: "An empty name falls back to 'Controller'."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.controllerChipHelp(controllerName: row.controllerName,
                                                        isConnected: row.connected,
                                                        isDualSense: row.dualSense),
                           row.expected, "\(row.name): \(row.reason)")
        }
    }

    // MARK: - Pinned controller away

    func testPinnedControllerAwayNoteTable() {
        let blue = ConnectedController(id: "gamepad/DualSense Wireless Controller",
                                       profileID: "dualsense", displayName: "DualSense Wireless Controller")
        let other = ConnectedController(id: "gamepad/DualSense Wireless Controller#2",
                                        profileID: "dualsense", displayName: "DualSense Wireless Controller 2")
        let away = "DualSense Wireless Controller isn't connected — choose Automatic in Settings → Devices to use another controller"
        struct Row { let name: String; let connected: [ConnectedController]; let active: ConnectedController?; let pinnedID: String?; let expected: String?; let reason: String }
        let rows: [Row] = [
            Row(name: "automatic, nothing connected", connected: [], active: nil, pinnedID: nil, expected: nil,
                reason: "Nothing connected and no pin: the pairing steps are right."),
            Row(name: "automatic, one connected", connected: [blue], active: blue, pinnedID: nil, expected: nil,
                reason: "The slot is filled; there is nothing to explain."),
            Row(name: "pinned and present", connected: [blue, other], active: blue, pinnedID: blue.id, expected: nil,
                reason: "The pinned controller fills the slot."),
            Row(name: "pinned away, nothing else connected", connected: [], active: nil, pinnedID: blue.id, expected: nil,
                reason: "No controller is connected at all, so pairing steps are still reasonable."),
            Row(name: "pinned away, another connected", connected: [other], active: nil, pinnedID: blue.id, expected: away,
                reason: "A connected controller is ignored because of the pin — say so instead of telling the person to pair."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.pinnedControllerAwayNote(connected: row.connected, active: row.active,
                                                              pinnedID: row.pinnedID),
                           row.expected, "\(row.name): \(row.reason)")
        }
    }

    func testControllerChipHelpPrefersThePinnedAwayNote() {
        let note = "DualSense Wireless Controller isn't connected — choose Automatic in Settings → Devices to use another controller"
        XCTAssertEqual(ViewLogic.controllerChipHelp(controllerName: nil, isConnected: false, isDualSense: false,
                                                    pinnedAwayNote: note),
                       note, "An empty slot caused by an away pin explains the pin, not the pairing steps.")
        XCTAssertEqual(ViewLogic.controllerChipHelp(controllerName: nil, isConnected: false, isDualSense: false,
                                                    pinnedAwayNote: nil),
                       "No controller connected — pair one in Settings → Devices",
                       "Without an away pin the pointer to Settings → Devices stays.")
    }

    // MARK: - Permission banner

    func testPermissionAllowButtonTitleTable() {
        let rows: [(armed: Bool, expected: String, reason: String)] = [
            (false, "Allow", "A fresh request offers Allow (DESIGN v2.6 C)."),
            (true, "Confirm", "An armed destructive request is retitled Confirm for the second click."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.permissionAllowButtonTitle(armed: row.armed), row.expected,
                           "armed=\(row.armed): \(row.reason)")
        }
    }

    func testPermissionLegendTable() {
        let rows: [(armed: Bool, expected: String, reason: String)] = [
            (false, "✕ allow  ·  ○ deny", "The controller legend matches the Allow button."),
            (true, "✕ confirm  ·  ○ deny", "Once armed, ✕ confirms; ○ still denies."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.permissionLegend(armed: row.armed), row.expected,
                           "armed=\(row.armed): \(row.reason)")
        }
    }

    func testPermissionBannerTextTable() {
        struct Row { let name: String; let pending: AppState.PendingPermission; let expected: String; let reason: String }
        func pending(_ name: String, _ detail: String, destructive: Bool, armed: Bool) -> AppState.PendingPermission {
            AppState.PendingPermission(id: "req-1", name: name, detail: detail,
                                       isDestructive: destructive, armed: armed)
        }
        let rows: [Row] = [
            Row(name: "plain request with detail",
                pending: pending("Bash", "npm test", destructive: false, armed: false),
                expected: "The agent wants to: Bash — npm test",
                reason: "Tool name and detail are joined by an em dash."),
            Row(name: "plain request without detail",
                pending: pending("WebFetch", "", destructive: false, armed: false),
                expected: "The agent wants to: WebFetch",
                reason: "An empty detail drops the dash."),
            Row(name: "destructive, not yet armed",
                pending: pending("Bash", "rm -rf build", destructive: true, armed: false),
                expected: "DESTRUCTIVE: Bash — rm -rf build",
                reason: "Destructive requests are labeled loudly."),
            Row(name: "destructive and armed",
                pending: pending("Bash", "rm -rf build", destructive: true, armed: true),
                expected: "DESTRUCTIVE: Bash — rm -rf build — press ✕ again to confirm",
                reason: "Armed requests tell the person the next ✕ confirms."),
            Row(name: "destructive without detail, armed",
                pending: pending("delete", "", destructive: true, armed: true),
                expected: "DESTRUCTIVE: delete — press ✕ again to confirm",
                reason: "The confirm suffix does not depend on the detail."),
            Row(name: "armed but not destructive",
                pending: pending("Edit", "main.swift", destructive: false, armed: true),
                expected: "The agent wants to: Edit — main.swift",
                reason: "Only destructive requests get the confirm wording; armed alone does not change the text."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.permissionBannerText(row.pending), row.expected,
                           "\(row.name): \(row.reason)")
        }
    }

    // MARK: - Cost chip

    func testCostChipTable() {
        struct Row { let name: String; let reportsUSD: Bool; let usd: Double; let tokens: Int; let expected: ViewLogic.CostChip?; let reason: String }
        let dollarsHelp = "Total cost of this session so far (CLI estimate)"
        let tokensHelp = "Tokens this session — this harness doesn't report dollar cost"
        let rows: [Row] = [
            Row(name: "dollars at session start", reportsUSD: true, usd: 0, tokens: 0,
                expected: .init(label: "$0.0000", help: dollarsHelp),
                reason: "A harness that reports dollars always shows them, even before the first turn."),
            Row(name: "dollars under one", reportsUSD: true, usd: 0.0123, tokens: 0,
                expected: .init(label: "$0.0123", help: dollarsHelp),
                reason: "Below $1 the chip shows four decimals."),
            Row(name: "dollars at one", reportsUSD: true, usd: 1, tokens: 0,
                expected: .init(label: "$1.00", help: dollarsHelp),
                reason: "From $1 the chip shows two decimals."),
            Row(name: "dollars above one", reportsUSD: true, usd: 12.5, tokens: 0,
                expected: .init(label: "$12.50", help: dollarsHelp),
                reason: "Two decimals above $1."),
            Row(name: "just under one rounds up", reportsUSD: true, usd: 0.99999, tokens: 0,
                expected: .init(label: "$1.0000", help: dollarsHelp),
                reason: "Current behavior: the format is chosen before rounding, so this reads $1.0000."),
            Row(name: "dollars win over tokens", reportsUSD: true, usd: 0.5, tokens: 5000,
                expected: .init(label: "$0.5000", help: dollarsHelp),
                reason: "When dollars are reported, token counts are not shown."),
            Row(name: "no dollars, no tokens", reportsUSD: false, usd: 0, tokens: 0,
                expected: nil,
                reason: "Hidden when the harness reports nothing — never a misleading $0.00 (issue #12)."),
            Row(name: "no dollars, stray cost ignored", reportsUSD: false, usd: 3.2, tokens: 0,
                expected: nil,
                reason: "A cost value from a harness that doesn't report dollars is not trusted."),
            Row(name: "negative tokens", reportsUSD: false, usd: 0, tokens: -5,
                expected: nil,
                reason: "Only a positive token count shows the chip."),
            Row(name: "one token", reportsUSD: false, usd: 0, tokens: 1,
                expected: .init(label: "1 tok", help: tokensHelp),
                reason: "Small counts are shown exactly."),
            Row(name: "just under a thousand", reportsUSD: false, usd: 0, tokens: 999,
                expected: .init(label: "999 tok", help: tokensHelp),
                reason: "Below 1000 there is no k suffix."),
            Row(name: "exactly a thousand", reportsUSD: false, usd: 0, tokens: 1000,
                expected: .init(label: "1.0k tok", help: tokensHelp),
                reason: "From 1000 the count switches to thousands with one decimal."),
            Row(name: "thousands", reportsUSD: false, usd: 0, tokens: 15_500,
                expected: .init(label: "15.5k tok", help: tokensHelp),
                reason: "One decimal of thousands."),
            Row(name: "millions stay in k", reportsUSD: false, usd: 0, tokens: 1_234_567,
                expected: .init(label: "1234.6k tok", help: tokensHelp),
                reason: "Current behavior: there is no M unit, large counts stay in thousands."),
        ]
        for row in rows {
            XCTAssertEqual(ViewLogic.costChip(reportsCostUSD: row.reportsUSD,
                                              totalCostUSD: row.usd,
                                              totalTokens: row.tokens),
                           row.expected, "\(row.name): \(row.reason)")
        }
    }

    // MARK: - Portability

    /// Acceptance criterion of #126: the extracted rules import neither
    /// SwiftUI nor AppKit, so a non-macOS UI (and later the Rust core) can
    /// reuse them unchanged.
    func testViewLogicFileImportsNeitherSwiftUINorAppKit() throws {
        let source = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()      // PowerUpTests
            .deletingLastPathComponent()      // Tests
            .deletingLastPathComponent()      // package root
            .appendingPathComponent("Sources/PowerUp/ViewLogic.swift")
        let text = try String(contentsOf: source, encoding: .utf8)
        // An import declaration: optional attributes (`@testable`,
        // `@_exported`), then `import`, an optional kind (`struct`, …) and
        // the module path (`SwiftUI` or `SwiftUI.Color`).
        let imports: [[Substring]] = text.split(whereSeparator: \.isNewline)
            .map { $0.split(separator: " ").drop { $0.hasPrefix("@") } }
            .filter { $0.first == "import" }
            .map { Array($0) }
        XCTAssertTrue(imports.contains { $0.contains("Foundation") },
                      "Expected ViewLogic.swift to import Foundation only; found \(imports)")
        for forbidden in ["SwiftUI", "AppKit", "Cocoa", "UIKit"] {
            let found = imports.contains { tokens in
                tokens.contains { $0 == forbidden || $0.hasPrefix(forbidden + ".") }
            }
            XCTAssertFalse(found, "ViewLogic.swift must not import \(forbidden); found imports: \(imports)")
        }
    }

    // MARK: - Settings → Devices checks (DESIGN v2.53)

    func testInputMeterFractionIsEmptyForAnythingButALevel() {
        XCTAssertEqual(ViewLogic.inputMeterFraction(rms: .nan), 0, "NaN can't be in the shared table")
        XCTAssertEqual(ViewLogic.inputMeterFraction(rms: -0.5), 0)
        XCTAssertEqual(ViewLogic.inputMeterFraction(rms: .infinity), 1, "a clipped level is a full bar")
    }

    func testDevicesTabWordsSayWhatTheyDo() {
        XCTAssertTrue(ViewLogic.pairingLine.contains("Bluetooth settings"))
        XCTAssertTrue(ViewLogic.pairingLine.contains("PS and Create"))
        XCTAssertFalse(ViewLogic.speakerTestPhrase.isEmpty)
        XCTAssertTrue(ViewLogic.inputMeterCaption.contains("nothing is recorded or kept"))
    }

    // MARK: - The button editor's picture (DESIGN v2.54, v2.73)

    func testTheMacKeysPictureLeavesOutF21ToF24AndShortensTheDeck() throws {
        let picture = try XCTUnwrap(ProfilePicture.builtIn(forProfileID: DeviceProfile.keyboardID))
        let shown = DeviceProfile.keyboard.controls.filter(\.isReachableOnMac).map(\.id)
        XCTAssertEqual(shown.count, 8, "macOS hears F13–F20 only")
        XCTAssertEqual(picture.controls.count, 12, "the core draws all twelve, for Windows and Linux")
        let editor = ViewLogic.mappingEditor(pictureControlIDs: picture.controls.map(\.controlID),
                                             controlIDs: shown, picked: nil, listChosen: false)
        XCTAssertEqual(editor.mode, .picture, "keys the picture draws but macOS hides don't stop it")
        XCTAssertEqual(editor.selected, "f13")

        let cropped = ViewLogic.croppedPicture(picture, drawn: shown)
        XCTAssertEqual(cropped.controls.map(\.controlID), shown)
        XCTAssertFalse(cropped.body.contains { ["f21", "f22", "f23", "f24"].contains($0.controlID ?? "") },
                       "the last row's keycaps go with their keys")
        XCTAssertEqual(cropped.body.filter { $0.controlID != nil }.count, 8 * 5, "five pieces per keycap")
        // The crop is one row: from the bottom of F21's keycap to F17's.
        func keycapBottom(_ id: String) -> CGFloat {
            picture.body.filter { $0.controlID == id }.map(\.bounds.maxY).max() ?? 0
        }
        let crop = keycapBottom("f21") - keycapBottom("f17")
        XCTAssertGreaterThan(crop, 40)
        XCTAssertEqual(cropped.height, picture.height - crop, accuracy: 0.01)
        // Every deck plate is that much shorter, so it keeps its margin
        // under F17–F20 as it had under F21–F24.
        let decks = zip(picture.body.filter { $0.tag == .deck }, cropped.body.filter { $0.tag == .deck })
        XCTAssertEqual(Array(decks).count, 5)
        for (whole, shorter) in decks {
            guard case .rect(let before, _) = whole.geometry, case .rect(let after, _) = shorter.geometry else {
                return XCTFail("a deck plate is a rect")
            }
            XCTAssertEqual(after.minY, before.minY)
            XCTAssertEqual(after.height, before.height - crop, accuracy: 0.01)
            XCTAssertEqual(shorter.bounds.maxY, whole.bounds.maxY - crop, accuracy: 0.01)
        }
        let innerDeck = try XCTUnwrap(cropped.body.filter { $0.tag == .deck }.last)
        XCTAssertGreaterThan(innerDeck.bounds.maxY, keycapBottom("f17"), "the deck still holds the keys")
        XCTAssertLessThanOrEqual(cropped.body.map(\.bounds.maxY).max() ?? 0, cropped.height,
                                 "nothing hangs below the cropped canvas")
        XCTAssertEqual(ViewLogic.croppedPicture(picture, drawn: picture.controls.map(\.controlID)), picture,
                       "every key drawn: nothing cropped")
    }

    func testAGamepadPictureKeepsItsWholeCanvas() throws {
        for id in [DeviceProfile.dualSenseID, DeviceProfile.xboxID, DeviceProfile.genericGamepadID] {
            let picture = try XCTUnwrap(ProfilePicture.builtIn(forProfileID: id))
            let all = picture.controls.map(\.controlID)
            XCTAssertEqual(ViewLogic.croppedPicture(picture, drawn: all), picture,
                           "\(id): the grips reach below the controls and are never cropped")
        }
    }

    func testTheDualSensePictureHasTwoLightBarStripsAndCentredLabels() throws {
        let picture = try XCTUnwrap(ProfilePicture.builtIn(forProfileID: DeviceProfile.dualSenseID))
        XCTAssertEqual(picture.body.filter { $0.tag == .lightbar }.count, 2)
        XCTAssertEqual(picture.width, 520)
        for control in picture.controls {
            XCTAssertGreaterThan(control.labelSize, 0, control.controlID)
            XCTAssertEqual(control.hit.fill, .keyFill, control.controlID)
            XCTAssertEqual(control.hit.stroke, .keyStroke, control.controlID)
            XCTAssertEqual(control.bounds, control.hit.bounds)
            if case .path(let segments) = control.hit.geometry {
                XCTAssertFalse(segments.isEmpty, "\(control.controlID)'s path crossed the bridge")
            }
        }
        // Create and Options are labelled beside their slanted pills, so
        // the words never run over the pill's edge (#299).
        for id in ["create", "options"] {
            let control = try XCTUnwrap(picture.controls.first { $0.controlID == id })
            XCTAssertFalse(control.bounds.insetBy(dx: -2, dy: 0).contains(control.labelCenter), id)
        }
    }

    func testARegisteredDeviceHasNoPictureSoItsEditorIsTheList() {
        let id = "test-registered-pad-254"
        DeviceProfile.registered[id] = DeviceProfile(id: id, displayName: "Test Pad", controls: [
            ControlDescriptor(id: "key-1", kind: .button, displayName: "Key 1", symbolName: "1.circle"),
        ])
        defer { DeviceProfile.registered[id] = nil }
        let profile = DeviceProfile.shown(forProfileID: id)
        XCTAssertEqual(profile.id, id)
        XCTAssertNil(ProfilePicture.builtIn(forProfileID: id))
        let editor = ViewLogic.mappingEditor(pictureControlIDs: nil, controlIDs: profile.controls.map(\.id),
                                             picked: nil, listChosen: false)
        XCTAssertEqual(editor.mode, .list)
        XCTAssertEqual(editor.selected, "key-1")
    }

    func testEveryBuiltInProfileHasAPictureOfItsControls() {
        for id in DeviceProfile.builtInIDs {
            let picture = ProfilePicture.builtIn(forProfileID: id)
            XCTAssertEqual(picture?.controls.map(\.controlID), DeviceProfile.builtIn(id: id)?.controls.map(\.id), id)
        }
        XCTAssertNil(ProfilePicture.builtIn(forProfileID: "Dualsense"), "ids are compared exactly")
    }

    // MARK: - Buttons test mode (DESIGN v2.55)

    func testAKeyProfileMatchesItsHoldIDWhateverIsInTheSlot() {
        let down = ["keyboard/f13", "r2"]
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.keyboardID, control: "f13",
                                           activeProfileID: DeviceProfile.dualSenseID, down: down))
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.keyboardID, control: "f14",
                                            activeProfileID: DeviceProfile.dualSenseID, down: down))
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.mediaKeysID, control: "playPause",
                                           activeProfileID: nil, down: ["media-keys/playPause"]))
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.mediaKeysID, control: "f13",
                                            activeProfileID: nil, down: down),
                       "another key profile's id is not this one's")
    }

    /// A shortcut's hold id is `shortcuts/<control>` (DESIGN v2.74 C).
    func testAShortcutMatchesItsHoldID() {
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.shortcutsID, control: "shortcut-1",
                                           activeProfileID: DeviceProfile.dualSenseID,
                                           down: ["shortcuts/shortcut-1"]))
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.shortcutsID, control: "shortcut-2",
                                            activeProfileID: DeviceProfile.dualSenseID,
                                            down: ["shortcuts/shortcut-1"]))
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.shortcutsID, control: "shortcut-1",
                                            activeProfileID: DeviceProfile.dualSenseID, down: ["shortcut-1"]),
                       "a raw id is a pad control, never a shortcut")
    }

    func testAPadControlLightsOnlyOnTheSlotsProfile() {
        let down = ["keyboard/f13", "r2"]
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.dualSenseID, control: "r2",
                                           activeProfileID: DeviceProfile.dualSenseID, down: down))
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.xboxID, control: "r2",
                                            activeProfileID: DeviceProfile.dualSenseID, down: down),
                       "the Xbox tab doesn't light for the DualSense's press")
        XCTAssertFalse(ViewLogic.isTestHeld(profileID: DeviceProfile.dualSenseID, control: "f13",
                                            activeProfileID: DeviceProfile.dualSenseID, down: down),
                       "a pad never matches a key's hold id")
    }

    func testTheTestLineNamesWhatAPressWouldDo() {
        XCTAssertEqual(ViewLogic.testPressLine(phase: .began, effect: .deliver(.sendPrompt("hi")),
                                               actionName: nil),
                       "Would run its action", "a delivery always has a name; the fallback still reads")
        XCTAssertEqual(ViewLogic.testPressLine(phase: .ended, effect: .endCapture, actionName: nil),
                       "Would stop recording")
    }

    // MARK: Profile for this controller (DESIGN v2.61)

    func testTheControllerProfileLineSaysWhichProfileAndWhy() {
        let matched = PadProfile(profileID: "acme-pad", source: .matched, fileName: "acme.json",
                                 reason: "Matched acme.json by name \"8BitDo*\"", elementControls: ["south": "jump"])
        XCTAssertEqual(ViewLogic.controllerProfileLine(matched, profileName: "Acme Pad"),
                       "Uses: Acme Pad — Matched acme.json by name \"8BitDo*\"")
        let picked = PadProfile(profileID: "xbox", source: .picked, fileName: nil, reason: "Picked by hand",
                                elementControls: [:])
        XCTAssertEqual(ViewLogic.controllerProfileLine(picked, profileName: "Xbox"), "Uses: Xbox — Picked by hand")
        XCTAssertEqual(ViewLogic.controllerProfileLine(PadProfile.builtIn("generic-gamepad"), profileName: "Other gamepad"),
                       "Uses: Other gamepad — Built in for this kind of controller")
        XCTAssertNil(ViewLogic.controllerProfileLine(nil, profileName: "Stream Deck"),
                     "hidden for a registered device or an empty slot")
    }

    func testTheControllerProfileMenuOffersGamepadsAndFilesThatFit() {
        func loaded(_ id: String, elements: [String: String]) -> LoadedProfile {
            LoadedProfile(fileName: "\(id).json", file: ProfileFile(
                profile: DeviceProfile(id: id, displayName: id, controls: []), defaultMapping: [:],
                match: nil, reportJSON: nil, elementControls: elements))
        }
        let files = [loaded("acme-pad", elements: ["south": "jump"]), loaded("pedal", elements: [:]),
                     loaded("old-pad", elements: ["south": "a"])]
        var config = AppConfig.defaultConfig()
        config.setPlugin(CoreBridge.pluginKey(.profile, "old-pad"), enabled: false)
        XCTAssertEqual(ViewLogic.controllerProfileChoices(files: files, inUse: nil, config: config),
                       ["dualsense", "xbox", "generic-gamepad", "acme-pad"],
                       "a pedal file never fits a gamepad; an off file is hidden")
        XCTAssertEqual(ViewLogic.controllerProfileChoices(files: files, inUse: "old-pad", config: config),
                       ["dualsense", "xbox", "generic-gamepad", "acme-pad", "old-pad"], "unless it is in use")
    }

    // MARK: - The Device first window (DESIGN v2.72)

    func testTheDrawersAreTheFootersFive() {
        XCTAssertEqual(ViewLogic.settingsSections.map(\.id), ["devices", "voice", "input", "feedback", "plugins"],
                       "No Buttons drawer (the window is the editor) and no General one.")
        XCTAssertEqual(ViewLogic.controlModeCards.map(\.title), ["Built-in", "Remote"],
                       "The glossary keeps the mode names on every OS.")
        for section in ViewLogic.settingsSections {
            XCTAssertNil(section.intro.range(of: #"\bagent\b"#, options: [.regularExpression, .caseInsensitive]),
                         "\(section.id): Harness, not a bare agent")
        }
    }

    func testProfileTabTitlesMatchTheEditorsTabs() {
        XCTAssertEqual(ViewLogic.profileTabs.map(\.title), ["DualSense", "Xbox", "Other gamepad", "Macro Pad", "Media Remote", "Keyboard"],
                       "The Keyboard (`shortcuts`) sits after the Media Remote; the F13–F24 chip is the Macro Pad (DESIGN v2.75).")
        XCTAssertEqual(ViewLogic.profileTabTitle(id: DeviceProfile.keyboardID, displayName: "F13–F24 Keys"), "Macro Pad",
                       "The id `keyboard` is the Macro Pad, whatever its display name.")
        XCTAssertEqual(ViewLogic.profileTabTitle(id: DeviceProfile.shortcutsID, displayName: "Shortcuts"), "Keyboard")
        XCTAssertEqual(ViewLogic.profileTabTitle(id: "fake-pedal", displayName: "Fake Pedal"), "Fake Pedal",
                       "A registered device's chip uses its own name.")
    }

    func testEveryActionHasItsHelpInBothModes() {
        let kinds = ["none", "pushToTalk", "approve", "reject", "interrupt", "stopSpeaking", "replayLastReply",
                     "toggleTTS", "newSession", "showWindow", "cycleModel", "cycleEffort", "cyclePermissionMode",
                     "cycleProject", "cycleFocus", "toggleControlMode", "sendPrompt", "pushToTalkDraft", "sendDraft"]
        for kind in kinds {
            for mode in ["builtin", "remote"] {
                let help = ViewLogic.actionHelp(kind: kind, controlMode: mode)
                if kind == "sendPrompt" {
                    XCTAssertNil(help, "Send Prompt's block says it")
                } else {
                    XCTAssertEqual(help?.hasSuffix("."), true, "\(kind) in \(mode)")
                }
            }
        }
    }

    func testTheStatusLineReadsTheChipRules() {
        let away = "DualSense Wireless Controller isn't connected — choose Automatic in Settings → Devices to use another controller"
        let view = ViewLogic.statusLine(status: "noController", controllerName: nil, isConnected: false,
                                        isDualSense: false, pinnedAwayNote: away,
                                        battery: ViewLogic.BatteryReading(level: 0.5, charging: false, wired: false),
                                        target: "Built-in", permissionPending: false)
        XCTAssertEqual(view.line, "No controller → Built-in", "A reading from a pad that left is never shown.")
        XCTAssertEqual(view.help, away)
        XCTAssertEqual(view.dot, "none")
    }
}
