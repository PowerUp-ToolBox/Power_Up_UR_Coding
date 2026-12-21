import XCTest
@testable import PowerUp

/// Covers the pure parts of the spoken-summaries feature (the prompt through
/// the bridge, the arguments and defaults in Swift). Tests never run real
/// `claude` sessions (see CLAUDE.md); the process path is exercised only
/// with a fake CLI (`SummaryServiceSIGPIPETests`). Every failure of that path
/// resolves to nil, which callers treat as "speak the full reply".
final class SummaryServiceTests: XCTestCase {

    func testInvocationIsOneShotToollessTextOut() {
        let arguments = SummaryService.arguments(model: "haiku")
        XCTAssertEqual(arguments, ["-p", "--model", "haiku",
                                   "--output-format", "text",
                                   "--permission-mode", "default"])
        XCTAssertFalse(arguments.contains("--input-format"),
                       "a summary call must never open a streaming session")
        XCTAssertFalse(arguments.contains("bypassPermissions"))
    }

    /// The prompt is the core's since slice 2.5 (`summary-prompt.json` pins
    /// it whole); SummaryService writes it to the process's stdin.
    func testPromptEmbedsTheReplyAndAsksForSpokenProse() throws {
        let prompt = try XCTUnwrap(CoreBridge.summaryPrompt(for: "I refactored the parser and all tests pass."))
        XCTAssertTrue(prompt.contains("I refactored the parser and all tests pass."))
        XCTAssertTrue(prompt.contains("READ ALOUD"))
        XCTAssertTrue(prompt.contains("same language"),
                      "non-English replies must get summaries in their language")
        XCTAssertTrue(prompt.contains("no markdown"))
    }

    func testConfigDefaultsAreOffAndHaiku() throws {
        let decoded = try AppConfig.decoded(from: Data("{}".utf8))
        XCTAssertFalse(decoded.speakSummaries, "summaries cost tokens — must be opt-in")
        XCTAssertEqual(decoded.summaryModel, "haiku")
    }

    func testBlankSummaryModelFallsBackToDefault() throws {
        let decoded = try AppConfig.decoded(from: Data(#"{"summaryModel":"  "}"#.utf8))
        XCTAssertEqual(decoded.summaryModel, "haiku")
    }
}

// MARK: - A prompt written to a summarizer that stopped reading (#213)

/// The prompt goes to a fake `claude` that closes its stdin at once, with
/// SIGPIPE at its default action, as in remote mode, where a Stop hook's
/// reply is summarized without either adapter having spawned. The write
/// must fail quietly and the completion bring nil, so the caller speaks the
/// full reply. Before #213 the signal terminated the app (here, the whole
/// test run); with SIGPIPE ignored but the legacy `FileHandle.write(_:)`,
/// the EPIPE became an uncatchable Objective-C exception instead.
@MainActor
final class SummaryServiceSIGPIPETests: XCTestCase {

    /// Closes stdin before reading a byte, prints nothing and lives on for a
    /// moment. No network and no real CLI.
    private static let deafCLI = "#!/bin/sh\nexec 0<&-\nsleep 1\n"

    func testAPromptToASummarizerThatClosedStdinFallsBackQuietly() async throws {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("deaf-claude-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let cli = directory.appendingPathComponent("claude")
        try Self.deafCLI.write(to: cli, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: cli.path)

        // An earlier test may have spawned an adapter, which ignores SIGPIPE
        // for the process; put the default back for this test only.
        var saved = sigaction()
        sigaction(SIGPIPE, nil, &saved)
        signal(SIGPIPE, SIG_DFL)
        defer { sigaction(SIGPIPE, &saved, nil) }

        // Larger than a pipe's 64 KB buffer, so the write is still waiting
        // when the child closes stdin, and must meet EPIPE.
        let reply = String(repeating: "The parser was refactored and every test passes. ", count: 4000)
        let service = SummaryService()
        let summary: String? = await withCheckedContinuation { continuation in
            service.summarize(reply, model: "haiku", claudePathOverride: cli.path) {
                continuation.resume(returning: $0)
            }
        }
        XCTAssertNil(summary, "a summarizer that never read the prompt yields no summary")
    }
}
