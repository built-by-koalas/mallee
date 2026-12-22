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

    func testACommandRunsOnceAndOnlyThatOnce() {
        launch("asks")
        see(button("Run the relay tests on box?"))
        button("Run the relay tests on box?").tap()
        see(app.buttons["Run once"])
        XCTAssertEqual(app.staticTexts["command"].label, "Command: cargo test --locked --test relay")
        XCTAssertTrue(button("don’t ask again").exists)
        expectation(for: NSPredicate(format: "enabled == true"), evaluatedWith: app.buttons["Run once"])
        waitForExpectations(timeout: 10)
        app.buttons["Run once"].tap()
        XCTAssertTrue(app.buttons["Run once"].waitForNonExistence(timeout: 10))
        see(app.buttons["Stop"])
    }

    private func readsToTheEndFirst() {
        let run = app.buttons["Run once"], why = app.staticTexts["Scroll to the end of the command to run it."]
        see(run)
        see(why)
        XCTAssertFalse(run.isEnabled)
        XCTAssertTrue(app.buttons["Don’t run"].isEnabled)
        for _ in 0..<30 where !run.isEnabled { app.scrollViews.firstMatch.swipeUp(velocity: .fast) }
        XCTAssertTrue(run.isEnabled)
        XCTAssertFalse(why.exists)
    }

    func testOneLongLineAlsoHasToBeReadToItsEndEvenAtTheLargestText() {
        for largest in [false, true] {
            launch("asks", largest: largest)
            see(button("Check every part?"))
            button("Check every part?").tap()
            readsToTheEndFirst()
        }
    }

    func testALongCommandShowsWholeAndACutOneCannotBeApproved() {
        launch("asks")
        see(button("Run this script?"))
        button("Run this script?").tap()
        readsToTheEndFirst()
        let command = app.staticTexts["command"].label
        XCTAssertTrue(command.contains("echo step 40") && command.hasSuffix("rm -rf ./build <U+202E># txt.sj"), command)
        app.buttons["Don’t run"].tap()
        see(app.buttons["Stop"])
        app.buttons["Back"].tap()
        see(button("Run a long command?"))
        button("Run a long command?").tap()
        see(app.staticTexts["Answer this on box"])
        XCTAssertFalse(app.buttons["Run once"].exists)
        XCTAssertFalse(app.buttons["Yes"].exists)
        shot("approve-elsewhere")
        app.buttons["Don’t run"].tap()
        see(app.buttons["Stop"])
    }

    func testAnEditSaysItsChangeIsNotShownAndReadsTheAnswerBack() {
        launch("asks")
        see(button("Edit src/relay.rs?"))
        button("Edit src/relay.rs?").tap()
        see(app.staticTexts["The change itself isn’t shown here."])
        XCTAssertFalse(app.buttons["Run once"].exists)
        shot("approve-edit")
        expectation(for: NSPredicate(format: "enabled == true"), evaluatedWith: app.buttons["Yes"])
        waitForExpectations(timeout: 10)
        app.buttons["Yes"].tap()
        see(app.alerts["Send this answer?"])
        app.alerts.buttons["Send answer"].tap()
        see(app.buttons["Stop"])
    }

    func testAQuestionThatChangesSendsNothing() {
        launch("changing")
        see(button("Run the relay tests on box?"))
        button("Run the relay tests on box?").tap()
        see(app.staticTexts["This question changed. Nothing was sent."])
        XCTAssertFalse(app.buttons["Run once"].exists)
        app.buttons["Show the new question"].tap()
        see(app.staticTexts["Delete the relay folder?"])
        XCTAssertEqual(app.staticTexts["command"].label, "Command: rm -rf relay")
    }

    // The same request, first cut and read to its end, then whole.
    func testACutCommandThatWasReadDoesNotCountForTheWholeOne() {
        launch("growing")
        see(button("Run the relay tests on box?"))
        button("Run the relay tests on box?").tap()
        see(app.staticTexts["Do you want to proceed?"])
        XCTAssertTrue(app.staticTexts["Bash command\nCount the steps"].exists)
        XCTAssertFalse(app.buttons["Run once"].exists)
        shot("approve-box")
        see(app.staticTexts["This question changed. Nothing was sent."])
        app.buttons["Show the new question"].tap()
        readsToTheEndFirst()
    }

    func testShotsOfTheApproveSheet() {
        for (name, title) in [("approve", "Run the relay tests on box?"), ("approve-long", "Run this script?")] {
            looks(name, sample: "asks") {
                see(button(title))
                button(title).tap()
                see(app.buttons["Run once"])
            }
        }
    }

    private func openNewThread(codex: Bool = true) {
        see(app.buttons["Ask koala, or start a thread"])
        app.buttons["Ask koala, or start a thread"].tap()
        see(app.buttons["Machine: MacBook"])
        guard codex else { return }
        button("Agent:").tap()
        app.buttons["codex"].tap()
        see(app.buttons["Project: mallee"])
        button("Model and effort").tap()
        app.buttons["High"].tap()
        see(app.buttons["Model and effort: High"])
    }

    func testANewThreadStartsWhereItWasToldAndKeepsAnUnsentDraft() {
        launch()
        openNewThread()
        XCTAssertFalse(app.buttons["Start"].isEnabled)
        button("Worktree:").tap()
        app.buttons["New worktree"].tap()
        see(app.buttons["Worktree: New worktree"])
        let field = app.descendants(matching: .any).matching(identifier: "work").firstMatch
        field.tap()
        field.typeText("Make saving atomic")
        app.buttons["Close"].tap()
        app.buttons["Ask koala, or start a thread"].tap()
        see(app.buttons["Worktree: New worktree"])
        XCTAssertEqual(field.value as? String, "Make saving atomic")
        expectation(for: NSPredicate(format: "enabled == true"), evaluatedWith: app.buttons["Start"])
        waitForExpectations(timeout: 10)
        app.buttons["Start"].tap()
        see(button("Read 4 files, wrote 1"))
    }

    func testShotsOfANewThread() {
        looks("new") { openNewThread() }
    }

    private func openAtomic(_ page: String) {
        see(button("Make saving atomic"))
        button("Make saving atomic").tap()
        see(app.buttons["More"])
        see(app.staticTexts["The plan is ready, and so is the change."])
        app.buttons["More"].tap()
        app.buttons[page].tap()
    }

    func testAPlanTakesACommentAndStarts() {
        launch()
        openAtomic("Plan")
        see(button("Step 2."))
        XCTAssertTrue(app.staticTexts["Windows. Renaming over an open file fails there."].exists)
        button("Step 2.").tap()
        app.typeText("Same folder")
        app.buttons["Send comment"].tap()
        see(app.staticTexts["Comment sent."])
        app.buttons["Start"].tap()
        see(app.buttons["More"])
    }

    func testACommentTheAgentNeverGotIsBackOnItsStep() {
        launch("changing")
        openAtomic("Plan")
        see(button("Step 2."))
        button("Step 2.").tap()
        app.typeText("Same folder")
        app.buttons["Send comment"].tap()
        see(app.staticTexts["Comment not sent. Its agent did not start."])
        XCTAssertTrue(button("Step 2.").isSelected)
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "value == 'Same folder'")).firstMatch.exists)
        XCTAssertTrue(app.buttons["Send comment"].isEnabled)
    }

    func testAChangedPlanDoesNotStart() {
        launch("changing")
        openAtomic("Plan")
        see(button("Step 2."))
        app.buttons["Start"].tap()
        see(app.staticTexts["The plan changed. Nothing was sent. This is the new one."])
        XCTAssertTrue(button("Step 1. Write the new text to a temp file in its folder").exists)
        expectation(for: NSPredicate(format: "enabled == true"), evaluatedWith: app.buttons["Start"])
        waitForExpectations(timeout: 10)
    }

    func testAnApprovalOpensThePlanAndAnyLineTakesAComment() {
        launch("approval")
        see(button("Would you like to proceed?"))
        button("Would you like to proceed?").tap()
        see(app.buttons["Start"])
        XCTAssertFalse(button("manually approve").exists)
        see(button("Write each note to a temp file first."))
        app.buttons["Back to the thread"].tap()
        see(app.buttons["Read the plan"])
        app.buttons["Read the plan"].tap()
        see(button("Rename it over the old one."))
        button("Rename it over the old one.").tap()
        app.typeText("Same folder")
        app.buttons["Send comment"].tap()
        see(app.staticTexts["Comment sent."])
    }

    func testAReviewWalksItsStopsAndAsksForAFix() {
        launch()
        openAtomic("Review")
        see(app.staticTexts["Stop 1 of 3"])
        XCTAssertTrue(app.staticTexts["Removed line 213:   fs::write(&path, note.body())?;"].exists)
        app.buttons["Ask codex to fix"].tap()
        see(app.buttons["Sent to codex"])
        app.buttons["Next stop"].tap()
        see(app.staticTexts["Stop 2 of 3"])
        XCTAssertFalse(button("to fix").exists)
        app.buttons["Previous stop"].tap()
        see(app.staticTexts["Stop 1 of 3"])
        app.buttons["Next stop"].tap()
        app.buttons["Next stop"].tap()
        app.buttons["Done"].tap()
        see(app.buttons["More"])
    }

    func testAReviewThatChangedIsReadAgainAndNothingIsSent() {
        launch("changing")
        openAtomic("Review")
        see(app.buttons["Ask codex to fix"])
        app.buttons["Ask codex to fix"].tap()
        see(app.staticTexts["The review changed. Nothing was sent. This is the new one."])
        XCTAssertTrue(app.staticTexts["Stop 1 of 3"].exists)
        XCTAssertFalse(button("to fix").exists || button("Sent to").exists)
    }

    func testShotsOfThePlan() {
        looks("plan") {
            openAtomic("Plan")
            see(button("Step 2."))
            button("Step 2.").tap()
        }
    }

    func testShotsOfAPlanWithoutSteps() {
        looks("plan-lines", sample: "approval") {
            see(button("Would you like to proceed?"))
            button("Would you like to proceed?").tap()
            see(button("Write each note to a temp file first."))
        }
    }

    func testShotsOfTheReview() {
        looks("review") {
            openAtomic("Review")
            see(app.staticTexts["Stop 1 of 3"])
        }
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

    func testEarlierMessagesComeAboveWhatWasRead() {
        for (look, largest) in [("light", false), ("large", true)] {
            launch("lively", largest: largest)
            for _ in 0..<8 where !button("Build the factory core").isHittable { app.swipeUp() }
            button("Build the factory core").tap()
            see(app.buttons["Stop"])
            let earlier = app.buttons["Show earlier messages"]
            for _ in 0..<60 where !(earlier.exists && earlier.isHittable) { app.swipeDown(velocity: .fast) }
            shot("thread-earlier-\(look)")
            let top = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'You: Go on with step'")).firstMatch.label
            let read = app.staticTexts[top].firstMatch
            let before = read.frame.minY
            Thread.sleep(forTimeInterval: 6) // A new exchange begins every four seconds.
            XCTAssertEqual(read.frame.minY, before, accuracy: 2, "nothing goes away above \(top)")
            earlier.tap()
            XCTAssertTrue(earlier.waitForNonExistence(timeout: 5), "that was all")
            Thread.sleep(forTimeInterval: 6)
            XCTAssertEqual(read.frame.minY, before, accuracy: 2, "\(top) stays where it was")
            shot("thread-earlier-\(look)-after")
            app.buttons["Latest message"].tap()
            Thread.sleep(forTimeInterval: 2)
            XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Working'")).firstMatch.isHittable, "and the end can be reached")
        }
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

    func testShotsOfTheFirstLaunch() {
        looks("first", sample: "first") { see(app.buttons["Connect your Mac"]) }
        looks("first-key", sample: "first") {
            see(app.buttons["Connect your Mac"])
            app.buttons["Connect your Mac"].tap()
            see(app.buttons["I pasted it"])
        }
        looks("first-host", sample: "first") {
            see(app.buttons["Connect your Mac"])
            app.buttons["Connect your Mac"].tap()
            see(app.buttons["I pasted it"])
            app.buttons["I pasted it"].tap()
            see(app.buttons["Connect"])
        }
    }

    func testAThreadKeptElsewhereSaysWhereToOpenIt() {
        looks("elsewhere") {
            for _ in 0..<8 where !button("Rotate relay keys").isHittable { app.swipeUp() }
            button("Rotate relay keys").tap()
            see(app.staticTexts["Open it on box"])
            XCTAssertTrue(app.buttons["Stop"].exists)
        }
    }

    func testShotsOfTheNotificationSettings() {
        looks("notices") {
            see(app.buttons["Connection"])
            app.buttons["Connection"].tap()
            see(app.buttons["Notifications"])
            app.buttons["Notifications"].tap()
            see(app.buttons["Close"])
        }
    }

    func testShotsOfHome() {
        looks("home") { see(button("Should a failed gate stop the run?")) }
    }
}
