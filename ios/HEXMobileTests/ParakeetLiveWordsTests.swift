import XCTest
@testable import HEX

/// Labs › Live words from the speech model: the lab's switch and key, when the keyboard reads the
/// recording again, and how a read becomes the words over the keys (`ParakeetLiveWords`). The
/// reads themselves run Parakeet in the keyboard, which only a physical iPhone shows
/// (`docs/verification.md`).
final class ParakeetLiveWordsTests: XCTestCase {
    private var suiteName: String!
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suiteName = "ParakeetLiveWordsTests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suiteName)
        defaults = nil
        suiteName = nil
        super.tearDown()
    }

    func testOffUntilTurnedOn() {
        let settings = ParakeetLiveWordsSettings(defaults: defaults)
        XCTAssertFalse(settings.isEnabled, "the lab starts off")
        settings.isEnabled = true
        XCTAssertTrue(ParakeetLiveWordsSettings(defaults: defaults).isEnabled, "the switch is the App Group key")
        XCTAssertEqual(
            ParakeetLiveWordsSettings.enabledKey,
            "experiments.parakeetLiveWords",
            "in-keyboard dictation reads the same key the app writes"
        )
    }

    func testTheLaunchArgumentTurnsItOn() {
        let settings = ParakeetLiveWordsSettings(defaults: defaults)
        settings.applyLaunchArguments(["HEXMobile", ParakeetLiveWordsSettings.launchArgument])
        XCTAssertTrue(settings.isEnabled)
    }

    func testReadsOnceASecondOfAudioCameInAndNeverTwoAtOnce() {
        let second = Int(ParakeetLiveWords.sampleRate)
        XCTAssertFalse(ParakeetLiveWords.shouldRead(samples: second / 2, lastReadAt: 0, reading: false), "too little audio to say anything")
        XCTAssertTrue(ParakeetLiveWords.shouldRead(samples: second, lastReadAt: 0, reading: false), "the first read after a second")
        XCTAssertFalse(ParakeetLiveWords.shouldRead(samples: second * 3, lastReadAt: 0, reading: true), "one read at a time")
        XCTAssertFalse(ParakeetLiveWords.shouldRead(samples: second + second / 2, lastReadAt: second, reading: false), "half a second since the last read")
        XCTAssertTrue(ParakeetLiveWords.shouldRead(samples: second * 2, lastReadAt: second, reading: false), "a second since the last read")
    }

    func testNoReadPastTheLongestClipTheModelTakes() {
        let past = Int((KeyboardParakeetBudget.longestAudio + 1) * ParakeetLiveWords.sampleRate)
        XCTAssertFalse(
            ParakeetLiveWords.shouldRead(samples: past, lastReadAt: past - 20_000, reading: false),
            "past it the dictation's text is Apple's, so Parakeet's words would be the wrong ones"
        )
    }

    /// Each read is the whole clip so far: it replaces the words, the last ones muted since the
    /// next read may still change them.
    func testAReadSettlesAllButItsLastWords() {
        let read = ParakeetLiveWords.transcript("Can you reply to Gianmarco about the LiteLLM image issue?")
        XCTAssertEqual(read.settled, "Can you reply to Gianmarco about the LiteLLM")
        XCTAssertEqual(read.tentative, "image issue?")
        XCTAssertEqual(read.text, "Can you reply to Gianmarco about the LiteLLM image issue?")
    }

    func testAShortReadIsAllTentative() {
        let read = ParakeetLiveWords.transcript(" Can you ")
        XCTAssertEqual(read.settled, "")
        XCTAssertEqual(read.tentative, "Can you")
        XCTAssertTrue(ParakeetLiveWords.transcript("").isEmpty, "nothing heard yet shows nothing")
    }
}
