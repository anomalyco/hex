import XCTest
@testable import HEX

/// iOS Lockdown Mode turns WebKit's `getUserMedia` and Web Audio off, which is the only way a
/// keyboard extension can lose the microphone without saying so: the capture page probes the APIs
/// as it loads and the answer is kept in the App Group (`KeyboardCaptureAvailability`), so the Hex
/// key says why instead of failing through the capture (#3683's neighbour, @Furion458).
final class KeyboardCaptureAvailabilityTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suite = "KeyboardCaptureAvailabilityTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        defaults = nil
        super.tearDown()
    }

    /// A capture page that reports either WebKit API missing is the whole signal: there is no
    /// other way to tell Lockdown Mode from a keyboard that simply couldn't start.
    func testACaptureThatReportsTheAPIsMissingIsUnavailable() {
        XCTAssertTrue(KeyboardWebCaptureCapability(hasGetUserMedia: false, hasAudioContext: false).isUnavailable)
        XCTAssertTrue(KeyboardWebCaptureCapability(hasGetUserMedia: false, hasAudioContext: true).isUnavailable)
        XCTAssertTrue(KeyboardWebCaptureCapability(hasGetUserMedia: true, hasAudioContext: false).isUnavailable)
        XCTAssertFalse(KeyboardWebCaptureCapability.available.isUnavailable)
        XCTAssertFalse(KeyboardWebCaptureCapability(hasGetUserMedia: true, hasAudioContext: true).isUnavailable)
    }

    /// The page's verdict is kept for the next dictation tap and the next keyboard, and only for
    /// the iOS version it was taken on: an OS update lifts or adds restrictions, so it asks again.
    func testTheVerdictIsKeptInTheAppGroupForThisIOSVersionOnly() {
        let store = KeyboardCaptureAvailability(defaults: defaults)
        XCTAssertFalse(store.isUnavailable, "nothing recorded yet: unknown, so the keyboard tries")

        store.record(KeyboardWebCaptureCapability(hasGetUserMedia: false, hasAudioContext: false))
        XCTAssertTrue(KeyboardCaptureAvailability(defaults: defaults).isUnavailable)
        XCTAssertEqual(defaults.object(forKey: KeyboardCaptureAvailability.availableKey) as? Bool, false)
        XCTAssertEqual(defaults.string(forKey: KeyboardCaptureAvailability.checkedOnKey), KeyboardCaptureAvailability.osVersion)

        store.record(.available)
        XCTAssertFalse(KeyboardCaptureAvailability(defaults: defaults).isUnavailable, "a microphone that works says nothing")

        store.record(KeyboardWebCaptureCapability(hasGetUserMedia: false, hasAudioContext: false), osVersion: "25.0")
        XCTAssertFalse(KeyboardCaptureAvailability(defaults: defaults).isUnavailable, "another iOS version's verdict is stale")

        store.forget()
        XCTAssertFalse(KeyboardCaptureAvailability(defaults: defaults).isUnavailable)
        XCTAssertFalse(KeyboardCaptureAvailability(defaults: nil).isUnavailable, "no App Group: never assume Lockdown Mode")
    }

    /// A capture that reports the APIs missing hands every dictation to Hex with that reason, and
    /// the tap says what happened, with Open Hex, instead of failing in the capture's error path.
    func testAMissingMicrophoneHandsDictationToHexWithItsOwnLine() {
        KeyboardCaptureAvailability(defaults: defaults).record(
            KeyboardWebCaptureCapability(hasGetUserMedia: false, hasAudioContext: false)
        )
        let selfDictation = KeyboardSelfDictation(defaults: defaults)
        XCTAssertEqual(
            selfDictation.handoffReason(osMajorVersion: 27, now: Date(), includeRecentHandoff: false),
            .webCapture,
            "the keyboard's own question says the microphone is gone"
        )
        XCTAssertFalse(selfDictation.dictatesItself(osMajorVersion: 27, now: Date()))

        let block = KeyboardDictationBlock.resolve(route: .opensHex(.webCapture), language: "en-US", osMajorVersion: 27)
        XCTAssertEqual(block, .webCapture)
        XCTAssertEqual(block?.line, "Lockdown Mode blocks dictation in the keyboard")
        XCTAssertEqual(block?.opensHex, true, "dictation in Hex works, so the line offers it")
        let route = DictationRoute.resolve(
            hasFullAccess: true, isModelInstalled: true, isWarmAvailable: false, localAvailable: false,
            opensHexReason: selfDictation.handoffReason(osMajorVersion: 27, now: Date(), includeRecentHandoff: false)
        )
        XCTAssertEqual(route, .opensHex(.webCapture))
        XCTAssertFalse(route.dictatesInPlace)

        // With the APIs there, nothing changes: the keyboard dictates by itself again.
        KeyboardCaptureAvailability(defaults: defaults).record(.available)
        XCTAssertNil(
            KeyboardSelfDictation(defaults: defaults)
                .handoffReason(osMajorVersion: 27, now: Date(), includeRecentHandoff: false)
        )
    }
}
