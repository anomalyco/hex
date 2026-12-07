import AVFAudio
import UIKit
import XCTest
@testable import HEX

@MainActor
final class KeyboardWarmDuckingTests: XCTestCase {
    private func snapshot(_ job: String = "job", appDucks: Bool = false) -> KeyboardSnapshot {
        KeyboardSnapshot(state: .recording, heartbeat: 100, expiresAt: 500,
                         recordingStartedAt: 100, jobID: job, appDucksOtherAudio: appDucks)
    }

    private func drain() { KeyboardWarmDucking.audioSessionQueue.sync {} }

    func testPlainPlaybackDucksEvenAtATrackBoundaryAndReleasesOnStop() {
        let session = RecordingAudioSession()
        session.isOtherAudioPlaying = false
        let ducker = KeyboardWarmDucking(session: session)
        ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                    now: 100, behavior: .lowerAudio)
        drain()
        XCTAssertEqual(session.category, .playback)
        XCTAssertEqual(session.mode, .default)
        XCTAssertEqual(session.categoryOptions, [.mixWithOthers, .duckOthers])
        XCTAssertEqual(session.calls.last, .active(true, []))
        ducker.end(owner: 1)
        XCTAssertEqual(session.calls.last, .active(false, .notifyOthersOnDeactivation))
        let calls = session.calls
        ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                    now: 100, behavior: .lowerAudio)
        drain()
        XCTAssertEqual(session.calls, calls, "a stale recording snapshot cannot undo Stop")
    }

    func testIdleAndUnchangedTicksDoNotReadSettingsOrTouchAudio() {
        let session = RecordingAudioSession()
        let ducker = KeyboardWarmDucking(session: session)
        var reads = 0
        func behavior() -> WhileDictatingAudioBehavior { reads += 1; return .lowerAudio }
        for _ in 0..<100 {
            ducker.sync(owner: 1, snapshot: .offline, eligible: true, coldCaptureActive: false,
                        now: 100, behavior: behavior())
        }
        XCTAssertEqual(reads, 0)
        XCTAssertTrue(session.calls.isEmpty)
        for _ in 0..<100 {
            ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                        now: 100, behavior: behavior())
        }
        drain()
        XCTAssertEqual(reads, 1)
        XCTAssertEqual(session.calls.count, 2)
        ducker.end()
    }

    func testAppDuckingPauseColdCaptureAndIneligibleKeyboardNeverAssert() {
        for (app, cold, eligible, behavior) in [
            (true, false, true, WhileDictatingAudioBehavior.lowerAudio),
            (false, true, true, .lowerAudio),
            (false, false, false, .lowerAudio),
            (false, false, true, .pauseMedia),
            (false, false, true, .doNothing)
        ] {
            let session = RecordingAudioSession()
            let ducker = KeyboardWarmDucking(session: session)
            ducker.sync(owner: 1, snapshot: snapshot(appDucks: app), eligible: eligible,
                        coldCaptureActive: cold, now: 100, behavior: behavior)
            drain()
            XCTAssertTrue(session.calls.isEmpty)
        }
    }

    func testHideRetireFullAccessLossAndColdCaptureReleaseBeforeFurtherTicks() {
        for cold in [false, true] {
            let session = RecordingAudioSession()
            let ducker = KeyboardWarmDucking(session: session)
            ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                        now: 100, behavior: .lowerAudio)
            ducker.sync(owner: 1, snapshot: snapshot(), eligible: cold, coldCaptureActive: cold,
                        now: 100, behavior: .lowerAudio)
            XCTAssertEqual(session.calls.last, .active(false, .notifyOthersOnDeactivation))
            let calls = session.calls
            for _ in 0..<100 {
                ducker.sync(owner: 1, snapshot: snapshot(), eligible: cold, coldCaptureActive: cold,
                            now: 100, behavior: .lowerAudio)
            }
            drain()
            XCTAssertEqual(session.calls, calls, "never deactivate underneath live WebKit capture")
        }
    }

    func testInterruptionResetResignAndWatchdogEndWithoutRearmingTheSameJob() {
        for name in [AVAudioSession.interruptionNotification, AVAudioSession.mediaServicesWereResetNotification,
                     UIApplication.willResignActiveNotification, .NSExtensionHostWillResignActive] {
            let session = RecordingAudioSession()
            let ducker = KeyboardWarmDucking(session: session)
            ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                        now: 100, behavior: .lowerAudio)
            NotificationCenter.default.post(name: name, object: nil)
            XCTAssertEqual(session.calls.last, .active(false, .notifyOthersOnDeactivation))
            XCTAssertFalse(ducker.isActive)
        }
        let session = RecordingAudioSession()
        let ducker = KeyboardWarmDucking(session: session)
        ducker.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                    now: 100, behavior: .lowerAudio)
        let old = ducker.generation
        ducker.sync(owner: 2, snapshot: snapshot("next"), eligible: true, coldCaptureActive: false,
                    now: 100, behavior: .lowerAudio)
        ducker.end(owner: 1) // An old controller hiding cannot unduck a newer controller.
        ducker.expire(generation: old)
        XCTAssertTrue(ducker.isActive)
        ducker.expire(generation: ducker.generation)
        XCTAssertEqual(session.calls.last, .active(false, .notifyOthersOnDeactivation))
        ducker.sync(owner: 2, snapshot: snapshot("next"), eligible: true, coldCaptureActive: false,
                    now: 100, behavior: .lowerAudio)
        XCTAssertFalse(ducker.isActive)
    }

    func testDeinitAndFailedActivationReleaseTheAssertion() {
        for fails in [false, true] {
            let session = RecordingAudioSession()
            session.refuseNextActivation = fails
            var ducker: KeyboardWarmDucking? = KeyboardWarmDucking(session: session)
            ducker?.sync(owner: 1, snapshot: snapshot(), eligible: true, coldCaptureActive: false,
                         now: 100, behavior: .lowerAudio)
            drain()
            ducker = nil
            XCTAssertEqual(session.calls.last, .active(false, .notifyOthersOnDeactivation))
        }
    }

    func testSnapshotDecodesAnOlderAppAndPreservesDuckingWhenDroppingStaleMessages() throws {
        let data = Data(#"{"state":"recording","heartbeat":100,"expiresAt":500,"audioLevel":0}"#.utf8)
        XCTAssertFalse(try JSONDecoder().decode(KeyboardSnapshot.self, from: data).appDucksOtherAudio)
        let current = KeyboardSnapshot(state: .recording, heartbeat: 100, expiresAt: 500,
                                       message: "old", appDucksOtherAudio: true)
        let decoded = try JSONDecoder().decode(KeyboardSnapshot.self, from: JSONEncoder().encode(current))
        XCTAssertTrue(decoded.appDucksOtherAudio)
        XCTAssertTrue(decoded.droppingStaleMessage(at: 100).appDucksOtherAudio)
    }

    func testOnlyExplicitValidNonOffWarmDurationsOptIn() throws {
        let name = "hex.warm.tests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let bridge = KeyboardBridge(defaults: defaults)
        XCTAssertEqual(bridge.defaultWarmDuration(osMajorVersion: 26), .off)
        XCTAssertFalse(bridge.hasExplicitWarmDuration)
        XCTAssertEqual(bridge.defaultWarmDuration(osMajorVersion: 25), .fifteenMinutes)
        XCTAssertFalse(bridge.hasExplicitWarmDuration)
        for duration in WarmSessionDuration.allCases {
            bridge.warmDuration = duration
            XCTAssertEqual(bridge.hasExplicitWarmDuration, duration != .off)
        }
        defaults.set("unknown", forKey: "settings.warmDuration")
        XCTAssertFalse(bridge.hasExplicitWarmDuration)
    }
}
