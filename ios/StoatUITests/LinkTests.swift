import XCTest

/// Optional end-to-end exercise on an isolated simulator. The invitation is
/// delivered to its pasteboard and never included in launch arguments.
final class LinkTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["STOAT_ISOLATED_LINK_TEST"] == "1",
                          "Needs a disposable computer and a fresh simulator pasteboard invitation")
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
    }

    func testPairAndRestore() {
        pairAndRestore(custom: false)
    }

    func testImportAndPairWithCustomRelay() {
        if app.alerts.firstMatch.waitForExistence(timeout: 2) {
            app.alerts.firstMatch.buttons["OK"].tap()
        }
        let advanced = app.buttons["relay.advanced"]
        XCTAssertTrue(advanced.waitForExistence(timeout: 8))
        advanced.tap()
        let button = app.buttons["relay.import"]
        XCTAssertTrue(button.waitForExistence(timeout: 8))
        button.tap()
        let item = app.descendants(matching: .any).matching(
            NSPredicate(format: "label BEGINSWITH %@", "Stoat-Relay-QA")
        ).firstMatch
        if !item.waitForExistence(timeout: 2) {
            let browse = app.buttons["Browse"].firstMatch
            if browse.exists {
                browse.tap()
            }
            let local = app.descendants(matching: .any)["On My iPhone"].firstMatch
            if local.waitForExistence(timeout: 3) {
                local.tap()
            }
        }
        XCTAssertTrue(item.waitForExistence(timeout: 12))
        item.tap()
        if app.buttons["Open"].waitForExistence(timeout: 2) {
            app.buttons["Open"].tap()
        }
        XCTAssertTrue(app.staticTexts["relay.url"].waitForExistence(timeout: 6))
        pairAndRestore(custom: true)
    }

    private func pairAndRestore(custom: Bool) {
        let manual = app.buttons["pair.manual"]
        XCTAssertTrue(manual.waitForExistence(timeout: 8))
        manual.tap()
        let paste = app.descendants(matching: .any)["pair.paste"]
        XCTAssertTrue(paste.waitForExistence(timeout: 6))
        paste.tap()
        let submit = app.buttons["pair.submit"]
        XCTAssertTrue(submit.wait(for: \.isEnabled, toEqual: true, timeout: 6))
        submit.tap()
        if custom {
            XCTAssertTrue(app.staticTexts["relay.target"].waitForExistence(timeout: 8))
            let confirm = app.buttons["relay.confirm"]
            XCTAssertTrue(confirm.isEnabled)
            confirm.tap()
        }
        let verification = app.staticTexts["pair.verification"]
        XCTAssertTrue(verification.waitForExistence(timeout: 20))
        XCTAssertTrue(app.buttons["workspace.menu"].waitForExistence(timeout: 110))
        app.terminate()
        app.launch()
        XCTAssertTrue(app.buttons["workspace.menu"].waitForExistence(timeout: 30))
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(app.buttons["workspace.menu"].waitForExistence(timeout: 30))
    }

    func testExistingTerminal() {
        let screen = app.descendants(matching: .any)["terminal.screen"].firstMatch
        XCTAssertTrue(screen.waitForExistence(timeout: 20))
        let relay = ProcessInfo.processInfo.environment["STOAT_TEST_RELAY"] == "1"
        if relay {
            for expected in ["RelayAndroid-7631", "Stoat-7632", "Stoat-7634"] {
                let predicate = NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", expected, expected)
                let received = XCTNSPredicateExpectation(predicate: predicate, object: screen)
                XCTAssertEqual(XCTWaiter.wait(for: [received], timeout: 15), .completed)
            }
        }
        let keyboard = app.buttons["terminal.keyboard"]
        XCTAssertTrue(keyboard.waitForExistence(timeout: 12))
        keyboard.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 8))
        let marker = relay ? "RelayiOS-7633" : "iOS-7620"
        app.typeText(relay ? "printf 'RelayiOS-%d\\n' 7633" : "printf 'iOS-%d\\n' 7620")
        app.typeText("\n")
        let output = NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", marker, marker)
        let written = XCTNSPredicateExpectation(predicate: output, object: screen)
        XCTAssertEqual(XCTWaiter.wait(for: [written], timeout: 25), .completed)
        keyboard.tap()
        app.buttons["workspace.menu"].tap()
        XCTAssertTrue(app.buttons["workspace.search"].waitForExistence(timeout: 5))
        app.buttons["drawer.close"].tap()
        XCTAssertTrue(screen.waitForExistence(timeout: 8))
    }

    func testTerminalSplits() {
        let split = app.buttons["workspace.split"]
        XCTAssertTrue(split.waitForExistence(timeout: 30))
        let current = app.buttons["workspace.title"]
        for axis in ["right", "down"] {
            let previous = current.label
            XCTAssertTrue(split.wait(for: \.isHittable, toEqual: true, timeout: 8))
            split.tap()
            let control = app.buttons["split.terminal." + axis]
            XCTAssertTrue(control.waitForExistence(timeout: 6))
            XCTAssertGreaterThanOrEqual(control.frame.width, 44)
            XCTAssertGreaterThanOrEqual(control.frame.height, 44)
            XCTAssertTrue(control.wait(for: \.isEnabled, toEqual: true, timeout: 8))
            control.tap()
            let changed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label != %@", previous), object: current)
            XCTAssertEqual(XCTWaiter.wait(for: [changed], timeout: 15), .completed)
            XCTAssertTrue(app.buttons["terminal.keyboard"].waitForExistence(timeout: 12))
        }
        app.buttons["workspace.menu"].tap()
        XCTAssertTrue(app.buttons["workspace.search"].waitForExistence(timeout: 6))
        let rows = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "workspace.session."))
        XCTAssertGreaterThanOrEqual(rows.count, 3)
        app.buttons["drawer.close"].tap()
    }
}
