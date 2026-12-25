import Foundation
import XCTest
@testable import PowerUp

/// A hermetic sandbox for constructing `AppState` through its test seam
/// (`AppState(configStore:…, sideEffects: [])`).
///
/// Everything AppState would read or write on disk is pointed at one temp
/// directory: the config file (injected `ConfigStore(fileURL:)`), the
/// per-project transcripts and the hook script (the support-directory
/// overrides) and `~/.claude/settings.json` (`HookInstaller.settingsURLOverride`),
/// so AppState's hook install/uninstall edits a throwaway copy. No controller, audio device listener, loopback port, keyboard
/// monitor, terminate observer or cmux probe is started, so a test needs no
/// hardware, prompts nobody and binds nothing. Remote mode delivers into
/// `injector` (a `RecordingInjector`) unless a test passes its own `remote`,
/// so nothing is ever typed into a real terminal. Shortcuts are held by a
/// `FakeHotKeys` registrar (the `.shortcuts` side effect is on, since the
/// registrar is fake), so no test ever registers a real global hot key.
///
/// Usage (from a `@MainActor` XCTestCase):
///
///     env = try AppStateTestEnvironment()        // setUp
///     let app = env.makeAppState()
///     ...
///     env.tearDown()                              // tearDown
@MainActor
final class AppStateTestEnvironment {

    /// Root of everything this environment writes.
    let directory: URL
    /// Where the injected config store reads and writes `config.json`.
    let configURL: URL
    /// Stands in for `~/Library/Application Support/PowerUp/`: transcripts
    /// and the hook script are written under it.
    let supportDirectory: URL
    /// Stands in for `~/.claude/settings.json` (where the remote-control
    /// hooks are registered).
    let settingsURL: URL
    /// Records what remote mode would type or press. The default `remote`
    /// service delivers here instead of into cmux or the frontmost app.
    let injector = RecordingInjector()

    /// - Parameter config: written to the sandboxed `config.json` before any
    ///   store reads it; nil starts from no file at all (first launch).
    init(config: AppConfig? = nil) throws {
        directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-appstate-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        configURL = directory.appendingPathComponent("config.json")

        supportDirectory = directory.appendingPathComponent("support", isDirectory: true)
        settingsURL = directory.appendingPathComponent("claude", isDirectory: true)
            .appendingPathComponent("settings.json")
        TranscriptStore.supportDirectoryOverride = supportDirectory
        HookInstaller.supportDirectoryOverride = supportDirectory
        HookInstaller.settingsURLOverride = settingsURL

        if let config {
            try ConfigStore.encode(config).write(to: configURL, options: .atomic)
        }
    }

    /// A config store reading and writing only the sandboxed config file.
    func makeConfigStore() -> ConfigStore {
        ConfigStore(fileURL: configURL)
    }

    /// AppState wired to real but unstarted services (pass your own to keep a
    /// handle on one), with every start-up side effect skipped. Pass a
    /// `FakeHarnessAdapter` as `harness` to script the session, and
    /// `SpeechService(engine: ScriptedSpeechEngine())` as `speech` to script
    /// what the microphone "hears", and a `ManualRemoteTurnClock` as `clock`
    /// to drive remote-turn expiry (and the error haptic's second buzz) by
    /// advancing time.
    ///
    /// The live defaults that would reach outside the test are closed off
    /// here, never left to AppState's production fallbacks: without a
    /// `harness`, a fresh `FakeHarnessAdapter` is the harness (so a send can
    /// never spawn a real `claude` or ACP agent); without a `clock`, a
    /// `ManualRemoteTurnClock` nobody advances (so nothing lands on wall-clock
    /// time); without a `remote`, remote mode delivers into `injector`.
    /// Without an `acpHarness`, the harness stands in for both adapters.
    func makeAppState(configStore: ConfigStore? = nil,
                      controller: ControllerService? = nil,
                      keySource: KeySourceService? = nil,
                      mediaKeySource: KeySourceService? = nil,
                      shortcuts: ShortcutService? = nil,
                      profileLibrary: ProfileLibrary? = nil,
                      speech: SpeechService? = nil,
                      tts: TTSService? = nil,
                      claude: ClaudeService? = nil,
                      harness: (any HarnessAdapter)? = nil,
                      acpHarness: (any HarnessAdapter)? = nil,
                      remote: RemoteControlService? = nil,
                      listener: RemoteListener? = nil,
                      audioDevices: AudioDeviceStore? = nil,
                      transcriptStore: TranscriptStore? = nil,
                      clock: (any RemoteTurnClock)? = nil,
                      sleepCenters: AppState.SleepCenters? = nil) -> AppState {
        let app = AppState(configStore: configStore ?? makeConfigStore(),
                 controller: controller,
                 keySource: keySource ?? KeySourceService(tap: FakeKeyTap(), access: FakeInputMonitoringAccess(granted: false)),
                 mediaKeySource: mediaKeySource ?? KeySourceService(
                     profileID: DeviceProfile.mediaKeysID, tap: FakeKeyTap(),
                     access: FakeInputMonitoringAccess(granted: false),
                     controlForKeyCode: KeySourceService.mediaControl(forKeyType:)),
                 shortcuts: shortcuts ?? Self.makeShortcutService(),
                 // Never the real ~/Library/Application Support/PowerUp/Profiles.
                 profileLibrary: profileLibrary
                     ?? ProfileLibrary(directory: directory.appendingPathComponent("Profiles", isDirectory: true)),
                 speech: speech,
                 tts: tts,
                 claude: claude,
                 harness: harness ?? FakeHarnessAdapter(),
                 acpHarness: acpHarness,
                 remote: remote ?? RemoteControlService(injector: injector),
                 listener: listener,
                 audioDevices: audioDevices,
                 transcriptStore: transcriptStore,
                 clock: clock ?? ManualRemoteTurnClock(),
                 // The sleep and lock observers only on centres the test
                 // posts to, never this Mac's.
                 sleepCenters: sleepCenters,
                 sideEffects: sleepCenters == nil ? [.shortcuts] : [.shortcuts, .sleepObserver])
        // No window in a test: never fall back to firing the real app
        // menu's Settings… item (DESIGN v2.72 F.6). A test that counts
        // reopens injects its own.
        app.reopenMainWindow = {}
        // Remote typing never waits on the keys really held on this Mac.
        app.modifierKeysHeld = { false }
        return app
    }

    /// A shortcut service on a fake registrar that reads nothing from this
    /// Mac: a US layout (every key by its place), no system shortcuts (the
    /// core's fallback list applies), no VoiceOver, no secure input.
    static func makeShortcutService(registrar: FakeHotKeys? = nil) -> ShortcutService {
        ShortcutService(registrar: registrar ?? FakeHotKeys(), layout: { .positional }, systemHotKeys: { _ in nil },
                        voiceOver: { false },
                        secureInputCheck: { false })
    }

    /// Parks the storage overrides in `TestSandbox.quarantine` (never back on
    /// the real folders) and deletes the sandbox.
    func tearDown() {
        TestSandbox.parkOverrides()
        try? FileManager.default.removeItem(at: directory)
    }
}

extension XCTestCase {
    /// Yields the main actor until `condition` holds, then asserts it. Enough
    /// turns for AppState's main-actor Tasks (the speech permission check, the
    /// coalesced status update after a service changes) to run. Bounded, so a
    /// broken seam fails instead of hanging. Never a sleep.
    @MainActor
    func settle(until condition: @autoclosure () -> Bool,
                file: StaticString = #filePath, line: UInt = #line) async {
        for _ in 0..<100 {
            if condition() { return }
            await Task.yield()
        }
        XCTAssertTrue(condition(), "condition never became true", file: file, line: line)
    }
}
