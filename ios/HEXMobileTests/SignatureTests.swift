import Foundation
import XCTest
@testable import HEX

/// Labs › Signature: the one line at the end of a dictation, as desktop's
/// `dictation::signature` and Android's `Signature` append it.
final class SignatureTests: XCTestCase {
    private var suiteName = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suiteName = "hex.tests.signature.(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    private var settings: SignatureSettings { SignatureSettings(defaults: defaults) }

    func testTheSignatureIsAppendedOnceOnItsOwnLine() {
        XCTAssertEqual(
            Signature.append("we ship friday", signature: Signature.defaultText, enabled: true),
            "we ship friday\nSent from Hex"
        )
        XCTAssertEqual(
            Signature.append("we ship friday\n", signature: Signature.defaultText, enabled: true),
            "we ship friday\n\nSent from Hex"
        )
    }

    func testASavedSignatureIsTrimmedBeforeItIsAppended() {
        XCTAssertEqual(
            Signature.append("hi", signature: "  Sent from Hex  ", enabled: true),
            "hi\nSent from Hex"
        )
    }

    func testOffAppendsNothing() {
        XCTAssertNil(Signature.append("we ship friday", signature: Signature.defaultText, enabled: false))
    }

    func testEmptyTextAppendsNothing() {
        XCTAssertNil(Signature.append("", signature: Signature.defaultText, enabled: true))
        XCTAssertNil(Signature.append("   \n\t", signature: Signature.defaultText, enabled: true))
    }

    func testAnEmptyOrWhitespaceSignatureAppendsNothing() {
        XCTAssertNil(Signature.append("we ship friday", signature: "", enabled: true))
        XCTAssertNil(Signature.append("we ship friday", signature: "  \n\t ", enabled: true))
    }

    func testTextThatAlreadyEndsWithTheSignatureIsLeftAlone() {
        XCTAssertNil(
            Signature.append("we ship friday\nSent from Hex", signature: Signature.defaultText, enabled: true)
        )
        XCTAssertNil(Signature.append("Sent from Hex", signature: Signature.defaultText, enabled: true))
        XCTAssertNil(
            Signature.append("we ship friday\nSent from Hex\n", signature: Signature.defaultText, enabled: true)
        )
    }

    func testASignatureThatEndsALineOfProseIsStillAppended() {
        XCTAssertEqual(
            Signature.append("I love Hex", signature: "Hex", enabled: true),
            "I love Hex\nHex"
        )
        XCTAssertEqual(
            Signature.append("we ship friday, Hex", signature: "Hex", enabled: true),
            "we ship friday, Hex\nHex"
        )
    }

    func testASignatureAfterALineBreakIsLeftAlone() {
        for text in [
            "we ship friday\nSent from Hex",
            "we ship friday\n  Sent from Hex",
            "we ship friday\r\nSent from Hex",
            "we ship friday\rSent from Hex",
            "\nSent from Hex",
        ] {
            XCTAssertNil(Signature.append(text, signature: Signature.defaultText, enabled: true), "\(text)")
            XCTAssertTrue(Signature.isSigned(text, signature: Signature.defaultText), "\(text)")
        }
    }

    func testASignatureMustBeOneLineOfAtMostTheLimit() {
        XCTAssertNil(Signature.textProblem(""))
        XCTAssertNil(Signature.textProblem("Sent from Hex"))
        XCTAssertEqual(Signature.textProblem("two\nlines"), .line)
        XCTAssertEqual(Signature.textProblem("two\r\nlines"), .line)
        XCTAssertNil(Signature.textProblem(String(repeating: "x", count: Signature.maxCharacters)))
        XCTAssertEqual(
            Signature.textProblem(String(repeating: "x", count: Signature.maxCharacters + 1)),
            .length
        )
    }

    func testASignatureRefusesLineAndControlCharacters() {
        for text in ["a\u{2028}b", "a\u{2029}b", "a\u{0085}b", "a\tb", "a\u{0007}b", "a\u{001b}b"] {
            XCTAssertEqual(Signature.textProblem(text), .line, "\(text.debugDescription)")
        }
    }

    func testATextThatIsOnlyTheSignatureIsNotSignedAgain() {
        XCTAssertNil(Signature.append(Signature.defaultText, signature: Signature.defaultText, enabled: true))
    }

    // MARK: - The saved settings

    func testTheLabIsOffAndUnsavedTextReadsAsTheDefault() {
        XCTAssertFalse(settings.isEnabled)
        XCTAssertEqual(settings.signedText, Signature.defaultText)
        // Off, the signed text is the text itself.
        XCTAssertEqual(settings.signed("we ship friday"), "we ship friday")
    }

    func testTurningItOnSignsWithTheSavedLine() {
        settings.isEnabled = true
        settings.signedText = "x"
        XCTAssertEqual(settings.signed("see you soon"), "see you soon\nx")
        XCTAssertEqual(settings.signed("see you soon\nx"), "see you soon\nx")
        XCTAssertTrue(settings.isSigned("see you soon\nx"))
    }

    func testAnInvalidSavedLineReadsAsTheDefault() {
        settings.signedText = "two\nlines"
        XCTAssertEqual(settings.signedText, Signature.defaultText)
        settings.signedText = String(repeating: "x", count: Signature.maxCharacters + 1)
        XCTAssertEqual(settings.signedText, Signature.defaultText)
    }

    func testAnEmptySavedLineStaysEmptyAndAppendsNothing() {
        settings.isEnabled = true
        settings.signedText = ""
        XCTAssertEqual(settings.signedText, "")
        XCTAssertEqual(settings.signed("we ship friday"), "we ship friday")
    }

    func testTheKeyboardReadsTheLineFromTheSharedDefaults() {
        settings.isEnabled = true
        settings.signedText = "x"
        // The keyboard reads the same App Group keys.
        XCTAssertEqual(defaults.bool(forKey: SignatureSettings.enabledKey), true)
        XCTAssertEqual(defaults.string(forKey: SignatureSettings.textKey), "x")
    }
}
