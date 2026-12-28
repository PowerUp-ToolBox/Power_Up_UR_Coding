import XCTest
import PowerUpCore

/// The activity feed half of the bridge (DESIGN v2.57): enums with named
/// payloads in, a list of records in and out, optional strings both ways,
/// all through the generated functions.
final class CoreActivityBridgeTests: XCTestCase {

    private let target = CoreActivityTarget(harness: "Claude Code", remote: "cmux ws 11")

    func testAPressCrossesAsItsSteps() throws {
        let talk = try activityPressEntry(
            control: "R2 Trigger", action: .pushToTalk,
            steps: [.noted(kind: .user, text: "Run the tests"),
                    .sentToHarness(text: "ultracode\n\nRun the tests")],
            target: target)
        XCTAssertEqual(talk.line, "R2 Trigger · Talk → sent \"Run the tests\" to Claude Code")
        XCTAssertEqual(talk.kind, .press)
        XCTAssertEqual(talk.action, "Talk")

        let escape = try activityPressEntry(control: "Circle (○)", action: .interrupt,
                                            steps: [.pressedKey(key: .escape)], target: target)
        XCTAssertEqual(escape.result, "pressed Esc in cmux ws 11")

        let unmapped = try activityPressEntry(control: "F19", action: .none, steps: [], target: target)
        XCTAssertEqual(unmapped.line, "F19 · has no job yet")
        XCTAssertEqual(try activityActionLabel(action: .sendPrompt(prompt: "x")), "Send prompt")
        XCTAssertEqual(try activityRefusal(refusal: .promptBoxEmpty), "the prompt box is empty")
        XCTAssertEqual(try activityRefusal(refusal: .nothingToReplay), "there's no reply to replay yet")
    }

    func testTargetsHooksAndTheFeedCross() throws {
        XCTAssertEqual(try activityHarnessTarget(harnessKind: "acp", acpAgent: "opencode"), "opencode (ACP)")
        XCTAssertEqual(try activityRemoteTarget(kind: "cmux", cmuxWorkspaceRef: nil, appName: nil,
                                                focusLabel: "my-app"),
                       "cmux ws ? · my-app")
        let hook = try XCTUnwrap(try activityHookEntry(kind: .stop, text: nil, cwd: "/work/my-app"))
        XCTAssertEqual(hook.line, "Claude Code · my-app → finished")
        XCTAssertEqual(hook.kind, .status)
        XCTAssertNil(try activityHookEntry(kind: .postToolUse, text: "Bash", cwd: "/work/my-app"))

        let failure = try activityDeliveryFailedEntry(target: "cmux ws 11", message: "")
        XCTAssertEqual(failure.kind, .failure)

        var feed: [CoreActivityEntry] = []
        for _ in 0..<25 { feed = try activityRecord(feed: feed, entry: failure) }
        feed = try activityRecord(feed: feed, entry: hook)
        XCTAssertEqual(feed.count, Int(try activityLimit()))
        XCTAssertEqual(feed.first, hook)
    }

    /// DESIGN v2.59 F: an Error note no press owns crosses as an optional
    /// failure line, naming the remote target in remote mode.
    func testAnErrorNoteCrossesAsAnOptionalFailureLine() throws {
        let note = try XCTUnwrap(try activityErrorNoteEntry(target: target, remoteMode: false,
                                                            message: " No Claude session is running. "))
        XCTAssertEqual(note.kind, .failure)
        XCTAssertEqual(note.line, "Claude Code · No Claude session is running.")
        XCTAssertEqual(try activityErrorNoteEntry(target: target, remoteMode: true, message: "Oops.")?.control,
                       "cmux ws 11")
        XCTAssertNil(try activityErrorNoteEntry(target: target, remoteMode: false, message: "  \n"))
    }
}
