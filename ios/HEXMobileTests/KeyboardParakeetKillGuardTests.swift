import XCTest
@testable import HEX

/// iOS ended the keyboard (over its memory limit) while it loaded or ran Parakeet, and the next
/// keyboard loaded the same model again: the keyboard fell back to the system keyboard every
/// time it opened (x.com/jakedowns/status/2130774212327403561, #2924).
final class KeyboardParakeetKillGuardTests: XCTestCase {
    private var defaults: UserDefaults!
    private var suite = ""

    override func setUp() {
        super.setUp()
        suite = "KeyboardParakeetKillGuardTests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        defaults = nil
        super.tearDown()
    }

    private func loads(_ multilingual: Bool = false, build: String = "200") -> ParakeetLoadGuard {
        KeyboardParakeetKillGuard.loads(multilingual: multilingual, defaults: defaults, build: build)
    }

    private func setAside(_ multilingual: Bool = false, build: String = "200") -> Bool {
        KeyboardParakeetKillGuard.isSetAside(multilingual: multilingual, defaults: defaults, build: build)
    }

    /// A keyboard process that iOS ended while it loaded the model, then the next one opening.
    private func keyboardEndedMidLoad(_ multilingual: Bool = false) {
        loads(multilingual).begin()
        KeyboardParakeetKillGuard.noteLaunch(defaults: defaults, build: "200")
    }

    func testTwoKeyboardsEndedMidLoadSetTheModelAsideAcrossProcesses() {
        KeyboardParakeetKillGuard.noteLaunch(defaults: defaults, build: "200")
        XCTAssertFalse(setAside())

        keyboardEndedMidLoad()
        XCTAssertFalse(setAside(), "one ended keyboard is no evidence: the next one loads it again")
        keyboardEndedMidLoad()
        XCTAssertTrue(setAside(), "the second in a row keeps the model out of the next keyboard")
        XCTAssertFalse(setAside(true), "Multilingual's model has its own record")
        XCTAssertFalse(setAside(build: "201"), "a new build tries again")
    }

    func testALoadOrTranscriptionThatReturnedIsNoStrike() {
        loads().begin()
        loads().end(loaded: false)
        KeyboardParakeetKillGuard.noteLaunch(defaults: defaults, build: "200")
        loads().begin()
        loads().end(loaded: false)
        KeyboardParakeetKillGuard.noteLaunch(defaults: defaults, build: "200")
        XCTAssertFalse(setAside(), "loads that failed in a living keyboard never set it aside")

        keyboardEndedMidLoad()
        loads().begin()
        loads().end(loaded: true)
        keyboardEndedMidLoad()
        XCTAssertFalse(setAside(), "a transcription that worked between them clears the first")
    }

    func testTryAgainForgetsBothModels() {
        keyboardEndedMidLoad()
        keyboardEndedMidLoad()
        keyboardEndedMidLoad(true)
        keyboardEndedMidLoad(true)
        XCTAssertTrue(setAside())
        XCTAssertTrue(setAside(true))

        KeyboardParakeetKillGuard.forget(defaults: defaults)
        XCTAssertFalse(setAside())
        XCTAssertFalse(setAside(true))
    }

    func testTheKeysAreTheKeyboardsOwn() {
        XCTAssertEqual(KeyboardParakeetKillGuard.model(multilingual: false), "keyboardParakeet")
        XCTAssertEqual(KeyboardParakeetKillGuard.model(multilingual: true), "keyboardParakeetUltra")
        XCTAssertNotEqual(KeyboardParakeetKillGuard.model(multilingual: false), "parakeet", "the app's guard stays separate")
    }
}
