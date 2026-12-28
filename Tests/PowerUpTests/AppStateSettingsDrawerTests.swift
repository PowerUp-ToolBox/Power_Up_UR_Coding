import XCTest
@testable import PowerUp

/// The settings drawer's state in AppState (DESIGN v2.72 F, ADR 0019),
/// through the seam: which section opens, what ⌘, does while one is open,
/// the way back to a closed main window, test mode ending, and when the
/// keyboard monitor takes Escape. No window exists in a test, so the
/// reopen closure is injected and counted.
@MainActor
final class AppStateSettingsDrawerTests: XCTestCase {

    private var env: AppStateTestEnvironment!

    override func setUpWithError() throws {
        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        env = try AppStateTestEnvironment(config: config)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
    }

    /// An AppState whose reopen closure counts its calls.
    private func makeApp() -> (AppState, () -> Int) {
        let app = env.makeAppState()
        var reopened = 0
        app.reopenMainWindow = { reopened += 1 }
        return (app, { reopened })
    }

    func testTheSectionsAreTheViewLogicSectionsInOrder() {
        XCTAssertEqual(SettingsSection.allCases.map(\.rawValue), ViewLogic.settingsSections.map(\.id))
    }

    func testNoDrawerShowsAtStart() {
        let (app, _) = makeApp()
        XCTAssertNil(app.shownSection)
    }

    func testTheFirstOpenShowsDevices() {
        let (app, _) = makeApp()
        app.openSettings(nil)
        XCTAssertEqual(app.shownSection, .devices)
    }

    func testOpeningASectionShowsIt() {
        let (app, _) = makeApp()
        app.openSettings(.input)
        XCTAssertEqual(app.shownSection, .input)
        app.openSettings(.plugins)
        XCTAssertEqual(app.shownSection, .plugins, "a pointer inside a drawer opens another section")
    }

    func testTheLastSectionIsRemembered() {
        let (app, _) = makeApp()
        app.openSettings(.voice)
        app.closeSettings()
        XCTAssertNil(app.shownSection)
        app.openSettings(nil)
        XCTAssertEqual(app.shownSection, .voice)
        XCTAssertEqual(app.lastSection, .voice)
    }

    func testCommandCommaWhileOpenFocusesTheDrawerAndDoesNotToggle() {
        let (app, _) = makeApp()
        app.openSettings(.feedback)
        let request = app.drawerFocusRequest
        app.openSettings(nil)
        XCTAssertEqual(app.shownSection, .feedback)
        XCTAssertEqual(app.drawerFocusRequest, request + 1)
        app.openSettings(.feedback)
        XCTAssertEqual(app.shownSection, .feedback, "its own entry never closes it")
        XCTAssertEqual(app.drawerFocusRequest, request + 2)
    }

    func testClosingWithNothingOpenDoesNothing() {
        let (app, _) = makeApp()
        app.closeSettings()
        XCTAssertNil(app.shownSection)
    }

    func testOpeningWithNoMainWindowReopensIt() {
        let (app, reopened) = makeApp()
        XCTAssertNil(app.mainWindow)
        app.openSettings(.devices)
        XCTAssertEqual(reopened(), 1)
        XCTAssertEqual(app.shownSection, .devices)
    }

    func testTheSettingsMenuItemOpensTheWindowItself() {
        let (app, reopened) = makeApp()
        app.openSettings(nil, reopeningWindow: false)
        XCTAssertEqual(reopened(), 0, "the menu item calls openWindow; firing itself again would loop")
        XCTAssertEqual(app.shownSection, .devices)
    }

    /// The pad's Show Window with the main window closed reopens it once
    /// and shows only the window, no drawer (v2.72 F.6).
    func testShowWindowFromThePadReopensTheWindowWithNoDrawer() async {
        let controller = ControllerService()
        let app = env.makeAppState(controller: controller)
        var reopened = 0
        app.reopenMainWindow = { reopened += 1 }
        app.configStore.config.mapping[.create] = .showWindow
        controller.simulateConnect()
        await settle(until: app.status == .idle)
        XCTAssertNil(app.mainWindow)

        controller.simulateButton(.create, pressed: true)
        controller.simulateButton(.create, pressed: false)
        await settle(until: reopened == 1)
        XCTAssertEqual(reopened, 1)
        XCTAssertNil(app.shownSection, "Show Window shows only the window")
    }

    /// The reopen path, when the menu's Settings… item (fired by the
    /// default fallback) opened the drawer on the way: Show Window still
    /// leaves no drawer.
    func testShowWindowClosesADrawerTheReopenOpened() async {
        let controller = ControllerService()
        let app = env.makeAppState(controller: controller)
        var reopened = 0
        app.reopenMainWindow = { [weak app] in
            reopened += 1
            app?.openSettings(nil, reopeningWindow: false)
        }
        app.configStore.config.mapping[.create] = .showWindow
        controller.simulateConnect()
        await settle(until: app.status == .idle)

        controller.simulateButton(.create, pressed: true)
        controller.simulateButton(.create, pressed: false)
        await settle(until: reopened == 1)
        XCTAssertNil(app.shownSection)
    }

    func testTheDefaultReopenPrefersTheCapturedOpenWindowAction() {
        let (app, reopened) = makeApp()
        var opened = 0
        app.mainWindowOpener = { opened += 1 }
        app.openMainWindowDirectly()
        XCTAssertEqual(reopened(), 0)
        XCTAssertEqual(opened, 1, "a direct openWindow call, not the app menu")
    }

    func testOpeningADrawerTurnsTestModeOff() {
        let (app, _) = makeApp()
        app.setButtonsTestMode(true)
        XCTAssertNotNil(app.buttonsTestMode)
        app.openSettings(.voice)
        XCTAssertNil(app.buttonsTestMode)
    }

    func testTheWindowLosingKeyTurnsTestModeOff() {
        let (app, _) = makeApp()
        app.setButtonsTestMode(true)
        app.windowResignedKey()
        XCTAssertNil(app.buttonsTestMode)
        XCTAssertNil(app.lastTestPress)
    }

    func testEscapeIsTakenOnlyWhenTheDrawerCanClose() {
        func consume(drawer: Bool, main: Bool, marked: Bool, sheet: Bool) -> Bool {
            AppState.shouldConsume(.closeSettings, drawerShown: drawer, eventInMainWindow: main,
                                   hasMarkedText: marked, sheetAttached: sheet)
        }
        XCTAssertTrue(consume(drawer: true, main: true, marked: false, sheet: false))
        XCTAssertFalse(consume(drawer: false, main: true, marked: false, sheet: false), "no drawer")
        XCTAssertFalse(consume(drawer: true, main: false, marked: false, sheet: false), "another window or panel")
        XCTAssertFalse(consume(drawer: true, main: true, marked: true, sheet: false), "an input method composing")
        XCTAssertFalse(consume(drawer: true, main: true, marked: false, sheet: true), "a sheet is up")
    }

    func testEveryOtherChordIsAlwaysTaken() {
        for command in [AppState.KeyboardCommand.dictateToggle, .talkToggle, .newSession, .sendDraft,
                        .openSettings] {
            XCTAssertTrue(AppState.shouldConsume(command, drawerShown: false, eventInMainWindow: false,
                                                 hasMarkedText: true, sheetAttached: true), "\(command)")
        }
    }
}
