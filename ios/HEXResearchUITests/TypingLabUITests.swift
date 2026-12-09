#if HEX_RESEARCH
import XCTest

final class TypingLabUITests: XCTestCase {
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
