import XCTest
@testable import HEX

/// Labs › Show what goes in: the lab's switch, its key, and when a dictation holds the text it
/// inserts (`ShowWhatGoesInSettings`). The hold itself runs in the keyboard, which only the
/// simulator's real keyboard shows (`docs/verification.md`).
@MainActor
final class ShowWhatGoesInTests: XCTestCase {
    private var suiteName: String!
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suiteName = "ShowWhatGoesInTests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suiteName)
        defaults = nil
        suiteName = nil
        super.tearDown()
    }

    func testOffUntilTurnedOn() {
        let settings = ShowWhatGoesInSettings(defaults: defaults)
        XCTAssertFalse(settings.isEnabled, "the lab starts off")
        settings.isEnabled = true
        XCTAssertTrue(ShowWhatGoesInSettings(defaults: defaults).isEnabled, "the switch is the App Group key")
        XCTAssertEqual(
            ShowWhatGoesInSettings.enabledKey,
            "experiments.showWhatGoesIn",
            "in-keyboard dictation reads the same key the app writes"
        )
    }

    func testTheLaunchArgumentTurnsItOn() {
        let settings = ShowWhatGoesInSettings(defaults: defaults)
        settings.applyLaunchArguments(["HEXMobile", ShowWhatGoesInSettings.launchArgument])
        XCTAssertTrue(settings.isEnabled)
    }

    /// Only a dictation whose preview showed words, with text to insert, while the keyboard is
    /// still in front (a hidden keyboard's dictation is held for its next visit, and one cut
    /// short goes in as before).
    func testHoldsOnlyWithAPreviewAndTextToInsert() {
        XCTAssertTrue(ShowWhatGoesInSettings.holds(
            enabled: true, previewShown: true, text: "Wir treffen uns um 10.", interrupted: false
        ))
        XCTAssertFalse(ShowWhatGoesInSettings.holds(
            enabled: false, previewShown: true, text: "Wir treffen uns um 10.", interrupted: false
        ), "the lab is off")
        XCTAssertFalse(ShowWhatGoesInSettings.holds(
            enabled: true, previewShown: false, text: "Wir treffen uns um 10.", interrupted: false
        ), "no preview showed words, so there is nothing on screen to correct")
        XCTAssertFalse(ShowWhatGoesInSettings.holds(
            enabled: true, previewShown: true, text: "  \n", interrupted: false
        ), "nothing heard, nothing to show")
        XCTAssertFalse(ShowWhatGoesInSettings.holds(
            enabled: true, previewShown: true, text: "Wir treffen uns um 10.", interrupted: true
        ), "a dictation the keyboard left is held for its next visit, never delayed")
    }

    /// The words on screen become the text that goes in, which is what the lab shows: the
    /// preview and the dictation's own text are two different reads of one recording.
    func testThePreviewCanTakeTheFinalWords() {
        let live = LiveDictationText()
        live.begin(showsPreview: true, typesIntoField: false)
        live.update(LiveTranscript(settled: "wir treffen uns um zehn", tentative: "punkt"))
        XCTAssertEqual(live.transcript?.text, "wir treffen uns um zehn punkt")

        live.update(LiveTranscript(settled: "Wir treffen uns um 10."))
        XCTAssertEqual(live.transcript?.settled, "Wir treffen uns um 10.")
        XCTAssertEqual(live.transcript?.tentative, "", "the tentative tail goes with the provisional read")
    }
}
