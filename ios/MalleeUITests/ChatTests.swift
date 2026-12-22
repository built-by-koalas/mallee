import XCTest

@MainActor
final class ChatTests: XCTestCase {
    private let app = XCUIApplication()

    private func launch(_ sample: String) {
        app.launchArguments = ["-sample", sample]
        app.launch()
    }

    func testSuggestionEditsTheSameComposer() {
        launch("old")
        XCTAssertTrue(app.buttons["New koala"].waitForExistence(timeout: 15))
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'Plan the release'")).firstMatch.tap()
        let add = app.buttons["Add"]
        XCTAssertTrue(add.waitForExistence(timeout: 15))
        XCTAssertFalse(app.buttons["Send"].isEnabled)
        add.tap()
        app.buttons["Where are we?"].tap()
        XCTAssertTrue(app.buttons["Send"].isEnabled)
        XCTAssertFalse(app.buttons["Dictate message"].exists)
    }

    func testAnOpenKeySaysHowToLimitItAndCanWait() {
        let line = app.buttons["This phone’s key can run any command on macbook.example. Limit it"]
        launch("home")
        XCTAssertTrue(app.buttons["Connection"].waitForExistence(timeout: 15))
        XCTAssertFalse(line.waitForExistence(timeout: 3))

        launch("openkey")
        XCTAssertTrue(line.waitForExistence(timeout: 15))
        line.tap()
        let copy = app.buttons["Copy new key line"]
        XCTAssertTrue(copy.waitForExistence(timeout: 5))
        copy.tap()
        XCTAssertTrue(app.buttons["Copied"].waitForExistence(timeout: 5))
        // The host still says so after a reconnect.
        app.buttons["Reconnect"].tap()
        XCTAssertTrue(line.waitForExistence(timeout: 15))
        line.tap()
        let later = app.buttons["Not now"]
        XCTAssertTrue(later.waitForExistence(timeout: 5))
        later.tap()
        XCTAssertTrue(line.waitForNonExistence(timeout: 5))
        launch("openkey")
        XCTAssertTrue(line.waitForExistence(timeout: 15))
    }

    func testFirstLaunchLeadsToAConnectedPhoneAndSaysWhatIsWrong() {
        launch("first")
        XCTAssertTrue(app.staticTexts["Your agents,\nwherever you are"].waitForExistence(timeout: 15))
        app.buttons["Connect your Mac"].tap()
        let line = app.staticTexts["line"]
        XCTAssertTrue(line.waitForExistence(timeout: 5))
        XCTAssertTrue(line.label.contains("authorized_keys") && line.label.contains("ssh-ed25519"))
        XCTAssertTrue(app.buttons["Share"].exists)
        app.buttons["Copy"].tap()
        XCTAssertTrue(app.buttons["Copied"].exists)
        app.buttons["I pasted it"].tap()
        let problem = app.staticTexts["problem"], connect = app.buttons["Connect"]
        XCTAssertTrue(connect.waitForExistence(timeout: 5))
        connect.tap()
        XCTAssertEqual(problem.label, "Enter the machine’s name or address.")
        app.textFields["Name or address"].tap()
        app.textFields["Name or address"].typeText("locked.example")
        app.textFields["User name on that machine"].tap()
        app.textFields["User name on that machine"].typeText("jo")
        connect.tap()
        let refused = NSPredicate(format: "label BEGINSWITH 'The machine does not know this phone’s key.'")
        expectation(for: refused, evaluatedWith: problem)
        waitForExpectations(timeout: 10)
        app.buttons["Back"].tap()
        XCTAssertTrue(app.buttons["I pasted it"].waitForExistence(timeout: 5))
        app.buttons["I pasted it"].tap()
        let host = app.textFields["Name or address"]
        XCTAssertTrue(host.waitForExistence(timeout: 5))
        host.tap()
        host.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 14) + "box.example")
        connect.tap()
        let trust = app.alerts.firstMatch
        XCTAssertTrue(trust.waitForExistence(timeout: 10))
        XCTAssertTrue(trust.staticTexts.matching(NSPredicate(format: "label CONTAINS 'ssh-keygen'")).firstMatch.exists)
        trust.buttons["Trust and connect"].tap()
        XCTAssertTrue(app.buttons["Search threads"].waitForExistence(timeout: 15))
    }
}
