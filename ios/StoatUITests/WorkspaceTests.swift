import XCTest

final class WorkspaceTests: XCTestCase {
    private let app = XCUIApplication()
    override func setUpWithError() throws {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
    }

    func testInitialPairingAndCameraFallback() {
        let scan = app.buttons["pair.scan"]
        XCTAssertTrue(scan.waitForExistence(timeout: 8))
        XCTAssertGreaterThanOrEqual(scan.frame.height, 44)
        scan.tap()
        let cancel = app.buttons["scanner.cancel"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 4))
        cancel.tap()
        XCTAssertTrue(app.buttons["pair.manual"].waitForExistence(timeout: 4))
    }

    func testPrivateRelayControlsAreExplicitAndCancelable() {
        let advanced = app.buttons["relay.advanced"]
        XCTAssertTrue(advanced.waitForExistence(timeout: 8))
        XCTAssertFalse(app.buttons["relay.edit"].exists)
        advanced.tap()
        XCTAssertTrue(app.buttons["relay.import"].waitForExistence(timeout: 4))
        app.buttons["relay.edit"].tap()
        let token = app.secureTextFields["Access token"]
        XCTAssertTrue(token.waitForExistence(timeout: 4))
        XCTAssertFalse(app.buttons["Apply"].isEnabled)
        app.buttons["Cancel"].tap()
        XCTAssertTrue(advanced.waitForExistence(timeout: 4))
        advanced.tap()
        XCTAssertFalse(app.buttons["relay.import"].exists)
        XCTAssertTrue(app.buttons["pair.scan"].exists)
    }

    func testBackgroundAndManualPairing() {
        XCTAssertTrue(app.buttons["pair.manual"].waitForExistence(timeout: 8))
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 8) ||
            app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 8))
        let manual = app.buttons["pair.manual"]
        XCTAssertTrue(manual.waitForExistence(timeout: 6))
        XCTAssertTrue(manual.isHittable)
        manual.tap()
        let submit = app.buttons["pair.submit"]
        XCTAssertTrue(submit.waitForExistence(timeout: 4))
        XCTAssertFalse(submit.isEnabled)
        let code = app.secureTextFields["pair.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 4))
        code.tap()
        code.typeText("not-a-pairing-code")
        XCTAssertFalse(submit.isEnabled)
        app.buttons["sheet.close"].tap()
        XCTAssertTrue(app.buttons["pair.scan"].waitForExistence(timeout: 4))
    }

    func testGuestSettingsFileActions() {
        let settings = app.buttons["workspace.settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 8))
        settings.tap()
        app.buttons["settings.sync"].tap()
        let open = app.buttons["settings.file.import"]
        XCTAssertTrue(open.waitForExistence(timeout: 5))
        app.buttons["Export JSON"].tap()
        XCTAssertTrue(app.buttons["settings.file.save"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["settings.file.share"].exists)
        XCTAssertTrue(app.staticTexts["stoat-settings.json"].exists)
        app.buttons["Done"].tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["settings.file.apply"].exists)
    }

    func testSettingsAndRotation() {
        let settings = app.buttons["workspace.settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 8))
        settings.tap()
        for section in ["general", "appearance", "terminal", "agents", "connection", "sync"] {
            let category = app.buttons["settings." + section]
            XCTAssertTrue(category.waitForExistence(timeout: 5))
            category.tap()
            XCTAssertTrue(app.staticTexts["settings.title." + section].waitForExistence(timeout: 5))
            if section == "sync" {
                XCTAssertTrue(app.buttons["account.login"].waitForExistence(timeout: 5))
                XCTAssertTrue(app.buttons["Export JSON"].waitForExistence(timeout: 5))
            }
            if section == "terminal" {
                XCTAssertTrue(app.buttons["terminal.cursor"].waitForExistence(timeout: 4))
                app.buttons["terminal.cursor"].tap()
                let line = app.buttons["cursor.underline"]
                XCTAssertTrue(line.waitForExistence(timeout: 4))
                line.tap()
                XCTAssertTrue(app.buttons["terminal.cursor"].waitForExistence(timeout: 3))
            }
            app.buttons["settings.back"].tap()
        }
        app.buttons["settings.back"].tap()
        XCTAssertTrue(app.buttons["pair.scan"].waitForExistence(timeout: 5))
        XCUIDevice.shared.orientation = .landscapeRight
        defer { XCUIDevice.shared.orientation = .portrait }
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        XCTAssertTrue(settings.isHittable)
    }
}
