#if HEX_RESEARCH
import XCTest

final class TypingLabUITests: XCTestCase {
    @MainActor
    func testPastedSetupLinkRequiresConfirmation() throws {
        let app = XCUIApplication()
        app.launch()
        let configure = app.buttons["Configure Crucible"]
        app.swipeUp()
        XCTAssertTrue(configure.waitForExistence(timeout: 10))
        configure.tap()
        let field = app.secureTextFields["research-setup-link"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("hexresearch://configure?endpoint=https%3A%2F%2Freceiver.example%2Fv1%2Fdrops%2Fkeyboard.touch&token=test-only-token-abcd&label=anomaly-dev")
        app.buttons["Review setup link"].tap()
        XCTAssertTrue(app.buttons["research-setup-save"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["https://receiver.example/v1/drops/keyboard.touch"].exists)
        XCTAssertTrue(app.staticTexts["Write-only token, ••••abcd"].exists)
        XCTAssertFalse(app.staticTexts["test-only-token-abcd"].exists)
        let image = XCTAttachment(screenshot: app.screenshot())
        image.name = "research-setup-confirmation"
        image.lifetime = .keepAlways
        add(image)
        app.buttons["research-setup-cancel"].tap()
        XCTAssertTrue(configure.waitForExistence(timeout: 5))
    }

    @MainActor
    func testTypingLabOpensWithNativeDrillControls() throws {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["Typing lab"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Train"].exists)
        XCTAssertTrue(app.buttons["Holdout"].exists)
        XCTAssertTrue(app.staticTexts["English QWERTY"].exists)
        XCTAssertTrue(app.staticTexts["Swipe paths"].exists)
        let image = XCTAttachment(screenshot: app.screenshot())
        image.name = "typing-lab"
        image.lifetime = .keepAlways
        add(image)
    }
}
#endif
