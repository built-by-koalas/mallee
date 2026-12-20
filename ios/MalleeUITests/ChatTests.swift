import XCTest

@MainActor
final class ChatTests: XCTestCase {
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-machine", "", "-conversation", ""]
        app.launch()
        return app
    }

    func testSuggestionEditsTheSameComposer() {
        let app = launch()
        let send = app.buttons["Send"]
        XCTAssertTrue(send.waitForExistence(timeout: 8))
        XCTAssertFalse(send.isEnabled)
        for title in ["Menu", "New chat", "Where are we?", "Connect to a machine", "Add", "Dictate message", "Send"] {
            let frame = app.buttons[title].frame
            XCTAssertGreaterThanOrEqual(min(frame.width, frame.height).rounded(), 44, title)
        }
        app.buttons["Where are we?"].tap()
        XCTAssertTrue(send.isEnabled)
        XCTAssertEqual(app.buttons.matching(identifier: "Dictate message").count, 1)
        XCTAssertTrue(app.textFields["Message koala"].exists || app.textViews["Message koala"].exists)
    }

    func testConnectKeepsAnUnsentDraftAndRejectsAnEmptyHost() {
        let app = launch()
        let message = app.textFields["Message koala"]
        message.tap()
        message.typeText("/")
        app.buttons["/status"].tap()
        XCTAssertEqual(message.value as? String, "Where are we?")
        app.buttons["Send"].tap()
        let alert = app.alerts["Connect over SSH"]
        XCTAssertTrue(alert.waitForExistence(timeout: 4))
        alert.buttons["Connect"].tap()
        XCTAssertTrue(app.staticTexts["Enter a host, user and valid SSH port."].waitForExistence(timeout: 4))
        XCTAssertEqual(message.value as? String, "Where are we?")
    }
}
