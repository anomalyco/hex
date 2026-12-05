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
        for pack in ["QWERTY", "Fast thumbs", "Swipe", "Bilingual", "Code"] {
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
    func testSpaceAndReturnAdvanceAndRoundsKeepGoing() throws {
        let app = launch(["--snap-state", "research-ready", "--research-skip-upload"])
        let start = app.buttons["research-start"]
        XCTAssertTrue(start.waitForExistence(timeout: 10))
        start.tap()
        XCTAssertTrue(app.staticTexts["research-prompt"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["1 / 5"].exists)
        let input = app.descendants(matching: .any)["research-input"]
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        input.typeText("quick ")
        XCTAssertTrue(app.staticTexts["2 / 5"].waitForExistence(timeout: 5))
        input.typeText("brown\n")
        XCTAssertTrue(app.staticTexts["3 / 5"].waitForExistence(timeout: 5))
        // The arrow does the same for swipe or voice input.
        input.typeText("jump")
        app.buttons["research-next"].tap()
        XCTAssertTrue(app.staticTexts["4 / 5"].waitForExistence(timeout: 5))
        attach(app, "research-typing")

        // The simulator's system keyboard logs no Hex touches, so the round fails closed
        // with nothing to review, and Keep training starts the next round in place.
        input.typeText("water ")
        XCTAssertTrue(app.staticTexts["5 / 5"].waitForExistence(timeout: 5))
        input.typeText("velvet ")
        let keepTraining = app.buttons["research-keep-training"]
        XCTAssertTrue(keepTraining.waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["research-review"].exists, "No review without a readable round.")
        attach(app, "research-round-end")
        keepTraining.tap()
        XCTAssertTrue(app.staticTexts["1 / 5"].waitForExistence(timeout: 5))
        app.buttons["research-end-round"].tap()
        XCTAssertTrue(start.waitForExistence(timeout: 5))
    }
}
#endif