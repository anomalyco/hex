#if HEX_RESEARCH
import XCTest

final class TypingLabUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ arguments: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        // A clean checklist each run; `--snap-state` fakes the keyboard's live setup state.
        app.launchArguments = ["--research-reset"] + arguments
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, labelContaining text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    /// Waits for the element's label to start with `prefix` ("1 word" never matches "11 words").
    private func wait(_ element: XCUIElement, labelStartsWith prefix: String, timeout: TimeInterval = 5) -> Bool {
        let predicate = NSPredicate(format: "label BEGINSWITH %@", prefix)
        return XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: element)], timeout: timeout) == .completed
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let image = XCTAttachment(screenshot: app.screenshot())
        image.name = name
        image.lifetime = .keepAlways
        add(image)
    }

    @MainActor
    func testChecklistShowsOnlyTheMissingKeyboardStep() throws {
        let app = launch(["--snap-state", "onboarding-setup"])
        XCTAssertTrue(app.staticTexts["Two steps, then just type."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["research-open-settings"].exists)
        XCTAssertTrue(element(app, labelContaining: "Not added").exists)
        // One step at a time: no upload buttons, no training, no settings jargon yet.
        XCTAssertFalse(app.buttons["research-paste-invite"].exists)
        XCTAssertFalse(app.buttons["research-start"].exists)
        XCTAssertFalse(element(app, labelContaining: "Crucible").exists)
        attach(app, "research-setup-checklist")

        app.buttons["research-skip-keyboard"].tap()
        let start = app.buttons["research-start"]
        let paste = app.buttons["research-paste-invite"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5) || start.exists)
        if paste.exists { app.buttons["research-skip-upload"].tap() }
        XCTAssertTrue(start.waitForExistence(timeout: 5))
    }

    @MainActor
    func testPastedSetupLinkRequiresConfirmation() throws {
        let app = launch(["--snap-state", "research-ready", "--research-skip-upload"])
        let settings = app.buttons["research-settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 10))
        settings.tap()
        let enter = app.buttons["research-enter-invite"]
        XCTAssertTrue(enter.waitForExistence(timeout: 5))
        enter.tap()
        let field = app.secureTextFields["research-setup-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("hexresearch://configure?endpoint=https%3A%2F%2Freceiver.example%2Fv1%2Fdrops%2Fkeyboard.touch&token=test-only-token-abcd&label=anomaly-dev")
        app.buttons["Review invite link"].tap()
        XCTAssertTrue(app.buttons["research-setup-save"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["https://receiver.example/v1/drops/keyboard.touch"].exists)
        XCTAssertTrue(app.staticTexts["Write-only token, ••••abcd"].exists)
        XCTAssertFalse(app.staticTexts["test-only-token-abcd"].exists)
        attach(app, "research-setup-confirmation")
        app.buttons["research-setup-cancel"].tap()
        XCTAssertTrue(enter.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["research-setup-save"].exists)
    }

    @MainActor
    func testReadyKeyboardGoesStraightToTraining() throws {
        let app = launch(["--snap-state", "research-ready", "--research-skip-upload"])
        let start = app.buttons["research-start"]
        XCTAssertTrue(start.waitForExistence(timeout: 10))
        for pack in ["Sentences", "QWERTY", "Fast thumbs", "Swipe", "Bilingual", "Code"] {
            XCTAssertTrue(app.buttons[pack].exists, pack)
        }
        XCTAssertFalse(app.descendants(matching: .any)["research-holdout-badge"].exists)
        attach(app, "research-home")

        // Settings keeps iOS keyboard setup apart from how the keyboard behaves.
        app.buttons["research-settings"].tap()
        XCTAssertTrue(app.buttons["Keyboard behavior"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Open iOS Settings"].exists, "A ready keyboard needs no trip to iOS Settings.")
        app.buttons["Holdout"].tap()
        attach(app, "research-settings")
        app.buttons["Done"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["research-holdout-badge"].waitForExistence(timeout: 5))
    }

    @MainActor
    func testSpaceAloneKeepsTheStreamGoingUntilDone() throws {
        let app = launch(["--snap-state", "research-ready", "--research-skip-upload", "--research-ordered"])
        let start = app.buttons["research-start"]
        XCTAssertTrue(start.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Sentences"].isSelected, "Sentences is the default pack.")
        start.tap()
        XCTAssertTrue(app.staticTexts["research-prompt"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["research-next-line"].exists, "The next sentence waits under this one.")
        let progress = app.descendants(matching: .any)["research-progress"]
        XCTAssertTrue(progress.waitForExistence(timeout: 5))
        XCTAssertTrue(wait(progress, labelStartsWith: "0 words"))
        // Space is the only way on: no arrow or next button beside the field.
        XCTAssertFalse(app.buttons["research-next"].exists)

        let input = app.descendants(matching: .any)["research-input"]
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        // The whole sentence goes in one field; the count moves word by word.
        input.typeText("the ")
        XCTAssertTrue(wait(progress, labelStartsWith: "1 word"))
        input.typeText("quick brown fox ")
        XCTAssertTrue(wait(progress, labelStartsWith: "4 words"))
        attach(app, "research-typing")
        // Space after the last word rolls into the next sentence.
        input.typeText("can jump over the fence ")
        XCTAssertTrue(wait(progress, labelStartsWith: "9 words"))
        XCTAssertTrue(element(app, labelContaining: "we should grab coffee").waitForExistence(timeout: 5))
        // A skipped word is left out without shifting the rest onto the wrong targets.
        input.typeText("we should coffee ")
        XCTAssertTrue(wait(progress, labelStartsWith: "12 words"))
        XCTAssertTrue(app.staticTexts["research-prompt"].exists)

        // The simulator's system keyboard logs no Hex touches, so there's nothing to review,
        // and Keep going starts the next session in place.
        app.buttons["research-done"].tap()
        let keepGoing = app.buttons["research-keep-training"]
        XCTAssertTrue(keepGoing.waitForExistence(timeout: 10))
        XCTAssertTrue(element(app, labelContaining: "12").exists, "The summary counts the words.")
        let reading = element(app, labelContaining: "Reading your session")
        let doneReading = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: reading)
        XCTAssertEqual(XCTWaiter().wait(for: [doneReading], timeout: 15), .completed)
        XCTAssertFalse(app.buttons["research-review"].exists, "No review without readable touches.")
        attach(app, "research-session-summary")
        keepGoing.tap()
        XCTAssertTrue(wait(progress, labelStartsWith: "0 words"))
        // Done before any word goes straight home.
        app.buttons["research-done"].tap()
        XCTAssertTrue(start.waitForExistence(timeout: 5))
    }}
#endif