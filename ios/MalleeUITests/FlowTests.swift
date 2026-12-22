import XCTest

// Every flow runs against the app's made-up host. None of them needs a machine or a key.
@MainActor
final class FlowTests: XCTestCase {
    private let app = XCUIApplication()

    private func launch(_ sample: String = "home", largest: Bool = false, dark: Bool = false) {
        continueAfterFailure = false
        app.launchArguments = ["-sample", sample]
        if largest { app.launchArguments += ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"] }
        app.launch()
        XCUIDevice.shared.appearance = dark ? .dark : .light
    }

    // TEST_RUNNER_SHOTS=<folder> keeps a picture of each screen in light, dark and the largest text.
    private func shot(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["SHOTS"], !folder.isEmpty else { return }
        Thread.sleep(forTimeInterval: 2)
        XCTAssertNoThrow(try XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(filePath: folder).appending(path: name + ".png")))
    }

    private func looks(_ name: String, sample: String = "home", _ visit: () -> Void) {
        for (look, dark, largest) in [("light", false, false), ("dark", true, false), ("large", false, true)] {
            launch(sample, largest: largest, dark: dark)
            visit()
            shot("\(name)-\(look)")
        }
    }

    private func button(_ words: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    private func see(_ element: XCUIElement, _ line: UInt = #line) {
        XCTAssertTrue(element.waitForExistence(timeout: 15), line: line)
    }

    func testHomeFiltersSearchesAndOpensAThread() {
        launch()
        see(button("Needs you. Should a failed gate stop the run?"))
        XCTAssertTrue(app.buttons["2 threads need you"].exists)
        for title in ["2 threads need you", "Search threads", "Connection", "koala’s conversations"] {
            let frame = app.buttons[title].frame
            XCTAssertGreaterThanOrEqual(min(frame.width, frame.height).rounded(), 44, title)
        }
        app.buttons["2 threads need you"].tap()
        XCTAssertFalse(button("Build the factory core").exists)
        app.buttons["2 threads need you"].tap()
        app.buttons["Search threads"].tap()
        app.textFields["Search threads"].typeText("atomic")
        XCTAssertFalse(button("Build the factory core").exists)
        XCTAssertTrue(button("Make saving atomic").exists)
        app.buttons["Close search"].tap()
        button("Machine:").tap()
        app.buttons["fedora"].tap()
        XCTAssertTrue(button("Match comments to plans").waitForExistence(timeout: 5))
        XCTAssertFalse(button("Build the factory core").exists)
        button("Match comments to plans").tap()
        see(app.staticTexts["Everything is in and all tests pass."])
        app.buttons["Back"].tap()
        see(button("Match comments to plans"))
        app.buttons["koala’s conversations"].tap()
        see(button("Relay plan review"))
    }

    func testMachinesThatAreMissingSayWhy() {
        launch("trouble")
        see(app.staticTexts["box is offline. It did not answer in 5 seconds."])
        XCTAssertTrue(app.staticTexts["fedora needs a newer mallee."].exists)
        XCTAssertTrue(app.buttons["1 thread needs you"].exists)
        XCTAssertTrue(button("Last seen. Start the phone app").exists)
        see(app.staticTexts["12 older threads on box are not listed."])
        shot("home-trouble")
    }

    func testAnOlderHostKeepsTheKoalaList() {
        launch("old")
        see(app.staticTexts["Koalas"])
        XCTAssertTrue(button("Plan the release").exists)
    }

    func testAThreadUnfoldsSteersAndOpensAHelper() {
        launch()
        see(button("Build the factory core"))
        button("Build the factory core").tap()
        see(button("Read 4 files, wrote 1"))
        XCTAssertFalse(app.staticTexts["Read gate.rs"].exists)
        button("Read 4 files, wrote 1").tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Read gate.rs'")).firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Stop"].isEnabled)
        let field = app.descendants(matching: .any)["Message"].firstMatch
        field.tap()
        field.typeText("Keep the old names")
        app.buttons["Send"].tap()
        see(app.staticTexts["You: Keep the old names"])
        see(button("factory-types"))
        button("factory-types").tap()
        see(app.staticTexts["Two of the four types are in."])
        app.buttons["Back"].tap()
        see(button("factory-types"))
        app.buttons["Back"].tap()
        see(app.buttons["Search threads"])
    }

    func testShotsOfAThread() {
        looks("thread") {
            see(button("Build the factory core"))
            button("Build the factory core").tap()
            see(button("Read 4 files, wrote 1"))
        }
    }

    func testTheLastRowScrollsClearOfTheBarAtTheLargestText() {
        launch(largest: true)
        see(button("Should a failed gate stop the run?"))
        for _ in 0..<6 { app.swipeUp(velocity: .fast) }
        let last = button("Rotate relay keys")
        see(last)
        XCTAssertLessThanOrEqual(last.frame.maxY, app.buttons["Ask koala, or start a thread"].frame.minY)
        shot("home-large-end")
    }

    func testEarlierShowsAPartUntilAskedForMoreAndSearchFindsTheRest() {
        launch("many")
        see(button("Rotate relay keys"))
        XCTAssertFalse(button("Old thread 40,").exists || button("Old thread 40.").exists)
        app.buttons["Search threads"].tap()
        app.textFields["Search threads"].typeText("thread 40")
        see(button("Old thread 40."))
        app.buttons["Close search"].tap()
        for _ in 0..<8 where !app.buttons["Show more"].isHittable { app.swipeUp() }
        app.buttons["Show more"].tap()
        see(button("Old thread 40."))
        XCTAssertFalse(app.buttons["Show more"].exists)
    }

    func testTheListKeepsScrollingWhileItChangesAtTheLargestText() {
        launch("lively", largest: true)
        see(button("Should a failed gate stop the run?"))
        for _ in 0..<8 { app.swipeUp(); app.swipeUp(); app.swipeDown() }
        XCTAssertTrue(app.buttons["Search threads"].isHittable)
    }

    func testAThreadKeepsScrollingWhileItChangesAtTheLargestText() {
        launch("lively", largest: true)
        for _ in 0..<8 where !button("Build the factory core").isHittable { app.swipeUp() }
        button("Build the factory core").tap()
        see(app.buttons["Stop"])
        for _ in 0..<8 { app.swipeDown(); app.swipeDown(); app.swipeUp() }
        XCTAssertTrue(app.buttons["Stop"].isHittable)
    }

    func testAFilterThatHidesEverythingSaysSo() {
        launch()
        see(app.buttons["2 threads need you"])
        app.buttons["2 threads need you"].tap()
        button("Machine:").tap()
        app.buttons["fedora"].tap()
        see(app.staticTexts["Nothing needs you on fedora"])
        shot("home-empty")
    }

    func testAThreadKeptElsewhereSaysWhereToOpenIt() {
        looks("elsewhere") {
            for _ in 0..<8 where !button("Rotate relay keys").isHittable { app.swipeUp() }
            button("Rotate relay keys").tap()
            see(app.staticTexts["Open it on box"])
            XCTAssertTrue(app.buttons["Stop"].exists)
        }
    }

    func testShotsOfHome() {
        looks("home") { see(button("Should a failed gate stop the run?")) }
    }
}
