import XCTest
import AppKit
@testable import PowerUp

/// Pins the keyboard chord → command mapping behind the local NSEvent
/// monitor (DESIGN v2.6). The monitor — not SwiftUI key equivalents —
/// delivers the app's shortcuts, so this table is the behavior.
final class KeyboardCommandTests: XCTestCase {

    private func command(_ key: String,
                         _ modifiers: NSEvent.ModifierFlags) -> AppState.KeyboardCommand? {
        AppState.keyboardCommand(forKey: key, modifiers: modifiers)
    }

    func testDictateToggleIsCommandD() {
        XCTAssertEqual(command("d", [.command]), .dictateToggle)
    }

    func testTalkToggleIsShiftCommandD() {
        XCTAssertEqual(command("d", [.command, .shift]), .talkToggle)
    }

    func testNewSessionIsCommandN() {
        XCTAssertEqual(command("n", [.command]), .newSession)
    }

    func testOpenSettingsIsCommandComma() {
        XCTAssertEqual(command(",", [.command]), .openSettings)
        XCTAssertNil(command(",", []))
        XCTAssertNil(command(",", [.command, .shift]))
    }

    /// Escape closes the settings drawer (DESIGN v2.72 F.5); with any
    /// modifier it is not ours. Whether the monitor takes it is
    /// `AppState.shouldConsume`'s (AppStateSettingsDrawerTests).
    func testCloseSettingsIsPlainEscape() {
        XCTAssertEqual(command("\u{1b}", []), .closeSettings)
        XCTAssertEqual(command("\u{1b}", [.capsLock]), .closeSettings)
        XCTAssertNil(command("\u{1b}", [.command]))
        XCTAssertNil(command("\u{1b}", [.shift]))
        XCTAssertNil(command("\u{1b}", [.option]))
    }

    func testSendDraftIsCommandReturnAndKeypadEnter() {
        XCTAssertEqual(command("\r", [.command]), .sendDraft)
        XCTAssertEqual(command("\u{3}", [.command]), .sendDraft)
    }

    func testPlainKeysPassThrough() {
        XCTAssertNil(command("d", []))
        XCTAssertNil(command("n", []))
        XCTAssertNil(command("\r", []))          // plain Return submits the field
        XCTAssertNil(command("\r", [.shift]))
    }

    func testExtraModifiersMakeChordNotOurs() {
        XCTAssertNil(command("d", [.command, .option]))
        XCTAssertNil(command("d", [.command, .control]))
        XCTAssertNil(command("n", [.command, .shift]))
        XCTAssertNil(command("\r", [.command, .shift]))
    }

    func testDeviceDependentFlagsAreIgnored() {
        // Caps Lock / fn / numeric-pad flags must not defeat a match.
        XCTAssertEqual(command("d", [.command, .capsLock]), .dictateToggle)
        XCTAssertEqual(command("\u{3}", [.command, .numericPad, .function]), .sendDraft)
    }

    func testUnrelatedKeysPassThrough() {
        XCTAssertNil(command("a", [.command]))
        XCTAssertNil(command("q", [.command]))
    }

    // MARK: The recorder goes first (DESIGN v2.74 E.6)

    private func route(_ type: NSEvent.EventType, recording: Bool, _ modifiers: NSEvent.ModifierFlags = [],
                       _ characters: String? = nil) -> AppState.KeyRoute {
        AppState.keyRoute(type: type, recording: recording, modifiers: modifiers, characters: characters)
    }

    /// While recording, the window's own shortcuts (⌘D, ⌘Q, Escape) are
    /// the recorder's: a chord PowerUp uses must still reach the core's
    /// check, which says why it can't be used.
    func testTheRecorderTakesEveryKeyWhileRecording() {
        XCTAssertEqual(route(.keyDown, recording: true, [.command], "d"), .record)
        XCTAssertEqual(route(.keyDown, recording: true, [.command], "q"), .record)
        XCTAssertEqual(route(.keyDown, recording: true, [], "\u{1b}"), .record)
        XCTAssertEqual(route(.keyUp, recording: true, [], "d"), .record)
        XCTAssertEqual(route(.flagsChanged, recording: true, [.control]), .record)
    }

    func testWithoutRecordingOnlyAKeyDownIsACommand() {
        XCTAssertEqual(route(.keyDown, recording: false, [.command], "d"), .command(.dictateToggle))
        XCTAssertEqual(route(.keyUp, recording: false, [.command], "d"), .pass)
        XCTAssertEqual(route(.keyDown, recording: false, [], "a"), .pass)
    }

    /// A modifier change has no characters: it is routed by its type alone
    /// and passes on untouched when nothing is recording.
    func testAModifierChangeNeverNeedsItsCharacters() {
        XCTAssertEqual(route(.flagsChanged, recording: false, [.command, .shift], nil), .pass)
        XCTAssertEqual(route(.mouseMoved, recording: true), .pass)
    }
}
