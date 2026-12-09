import UIKit
import XCTest
@testable import HEX

@MainActor
private final class SpyTrackpadHapticDriver: TrackpadHapticDriver {
    enum Call: Equatable {
        case impact(CGFloat)
        case prepareImpact
        case selection
        case prepareSelection
        case tearDown
    }

    private(set) var hasAllocatedImpactGenerator = false
    private(set) var calls: [Call] = []

    var triggers: [Call] {
        calls.filter {
            switch $0 {
            case .impact, .selection: true
            case .prepareImpact, .prepareSelection, .tearDown: false
            }
        }
    }

    var prepareCount: Int {
        calls.filter {
            switch $0 {
            case .prepareImpact, .prepareSelection: true
            case .impact, .selection, .tearDown: false
            }
        }.count
    }

    func impact(intensity: CGFloat) {
        hasAllocatedImpactGenerator = true
        calls.append(.impact(intensity))
    }

    func prepareImpact() {
        calls.append(.prepareImpact)
    }

    func selectionChanged() {
        calls.append(.selection)
    }

    func prepareSelection() {
        calls.append(.prepareSelection)
    }

    func tearDownImpact() {
        hasAllocatedImpactGenerator = false
        calls.append(.tearDown)
    }
}

@MainActor
private final class TrackpadUTF16Field: KeyboardTextTarget {
    private(set) var text: String
    private(set) var cursor: Int
    var autocapitalizationType: UITextAutocapitalizationType? = UITextAutocapitalizationType.none
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance? = .default
    var smartQuotesType: UITextSmartQuotesType?
    var smartDashesType: UITextSmartDashesType?

    init(text: String, cursor: Int? = nil) {
        self.text = text
        self.cursor = cursor ?? text.utf16.count
    }

    private func stringIndex(_ utf16Offset: Int) -> String.Index {
        let clamped = max(0, min(text.utf16.count, utf16Offset))
        let utf16 = text.utf16.index(text.utf16.startIndex, offsetBy: clamped)
        return String.Index(utf16, within: text) ?? text.endIndex
    }

    var documentContextBeforeInput: String? {
        String(text[..<stringIndex(cursor)])
    }

    var documentContextAfterInput: String? {
        String(text[stringIndex(cursor)...])
    }

    var hasText: Bool { !text.isEmpty }

    func insertText(_ inserted: String) {
        text.insert(contentsOf: inserted, at: stringIndex(cursor))
        cursor += inserted.utf16.count
    }

    func deleteBackward() {
        let end = stringIndex(cursor)
        guard end > text.startIndex else { return }
        let start = text.index(before: end)
        cursor -= text[start..<end].utf16.count
        text.removeSubrange(start..<end)
    }

    func adjustTextPosition(byCharacterOffset offset: Int) {
        cursor = max(0, min(text.utf16.count, cursor + offset))
    }
}

@MainActor
final class TrackpadHapticsTests: XCTestCase {
    private var suiteName: String!
    private var defaults: UserDefaults!
    private var now: TimeInterval = 100
    private var runningSystemMajorVersion = 0

    override func setUp() async throws {
        runningSystemMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
        suiteName = "TrackpadHapticsTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
        now = 100
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = runningSystemMajorVersion
        defaults.removePersistentDomain(forName: suiteName)
    }

    private func makeView(
        text: String = "hello world",
        hasFullAccess: Bool = true,
        haptics: Bool = true,
        trackpadHaptics: Bool = true
    ) -> (FullKeyboardView, FixtureTextTarget, SpyTrackpadHapticDriver) {
        let field = FixtureTextTarget(text: text)
        field.autocapitalizationType = UITextAutocapitalizationType.none
        let model = KeyboardViewModel()
        model.hasFullAccess = hasFullAccess
        let settings = FullKeyboardSettings(defaults: defaults)
        settings.haptics = haptics
        settings.trackpadHaptics = trackpadHaptics
        let ac = AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults))
        let view = FullKeyboardView(model: model, target: field, autocorrect: ac)
        view.frame = CGRect(x: 0, y: 0, width: 393, height: 262)
        view.layoutIfNeeded()
        view.engine.clock = { [unowned self] in self.now }
        view.engine.trackpadSelectionState.hapticsEnabled = settings.trackpadHaptics
        view.allowsHaptics = {
            TrackpadHapticFeedback.allows(
                hasFullAccess: model.hasFullAccess,
                hapticsEnabled: FullKeyboardSettings(defaults: self.defaults).haptics
            )
        }
        let spy = SpyTrackpadHapticDriver()
        view.trackpadHaptics.driver = spy
        return (view, field, spy)
    }

    private func spacePoint(in view: FullKeyboardView) -> CGPoint {
        let key = view.engine.layout.key(.space)!
        return CGPoint(x: key.frame.midX, y: key.frame.midY)
    }

    func testTrackpadHapticsSettingIsOnByDefaultAndPreservesExplicitOff() {
        let settings = FullKeyboardSettings(defaults: defaults)
        XCTAssertTrue(settings.trackpadHaptics, "on by default for new/unset users")
        XCTAssertTrue(FullKeyboardSettings(defaults: nil).trackpadHaptics, "unset without App Group")

        settings.trackpadHaptics = false
        XCTAssertFalse(FullKeyboardSettings(defaults: defaults).trackpadHaptics, "explicit false preserved")
        XCTAssertEqual(defaults.object(forKey: "experiments.trackpadHaptics") as? Bool, false)

        settings.applyLaunchArguments(["HEX", FullKeyboardSettings.trackpadHapticsLaunchArgument])
        XCTAssertTrue(FullKeyboardSettings(defaults: defaults).trackpadHaptics)
        XCTAssertEqual(defaults.object(forKey: "experiments.trackpadHaptics") as? Bool, true)
    }

    func testLatchFiresAtTrackpadActivationNotTouchDownOrSlideOrDuplicateHold() {
        let (view, field, spy) = makeView(text: "hello ", trackpadHaptics: false)
        let start = spacePoint(in: view)

        // 1. A normal quick space tap never fires the trackpad latch pop.
        view.plane.began(id: 1, sample: TypingLogTouchSample(point: start, timestamp: now))
        XCTAssertEqual(spy.triggers, [], "0 ms spacebar touch-down must not fire trackpad latch")
        now += 0.08
        view.plane.ended(id: 1, sample: TypingLogTouchSample(point: start, timestamp: now))
        XCTAssertEqual(spy.triggers, [])
        XCTAssertEqual(field.text, "hello  ")

        // 2. Holding spacebar to the 350 ms activation fires a single 0.55 rigid latch pop.
        now += 0.5
        view.plane.began(id: 2, sample: TypingLogTouchSample(point: start, timestamp: now))
        XCTAssertEqual(spy.triggers, [], "still silent before 350 ms hold")
        now += FullKeyboardEngine.trackpadHoldDelay
        view.engine.holdSpace(forTouch: 2)
        XCTAssertTrue(view.engine.isTrackpadActive)
        XCTAssertEqual(spy.triggers, [.impact(0.55)])

        // Duplicate hold callback while already latched must not double-fire.
        view.engine.holdSpace(forTouch: 2)
        XCTAssertEqual(spy.triggers, [.impact(0.55)])

        view.plane.ended(id: 2, sample: TypingLogTouchSample(point: start, timestamp: now + 0.05))
        XCTAssertFalse(view.engine.isTrackpadActive)

        // 3. Sliding before 350 ms (either single-language space drift or language swipe) never latches.
        let countBeforeSlides = spy.triggers.count
        now += 0.5
        view.engine.switchesLanguage = true
        view.plane.began(id: 3, sample: TypingLogTouchSample(point: start, timestamp: now))
        view.plane.moved(id: 3, sample: TypingLogTouchSample(point: CGPoint(x: start.x - 16, y: start.y), timestamp: now + 0.05))
        now += FullKeyboardEngine.trackpadHoldDelay
        view.engine.holdSpace(forTouch: 3)
        XCTAssertFalse(view.engine.isTrackpadActive)
        view.plane.ended(id: 3, sample: TypingLogTouchSample(point: CGPoint(x: start.x - 40, y: start.y), timestamp: now + 0.05))
        XCTAssertEqual(spy.triggers.count, countBeforeSlides, "language swipe must never fire trackpad latch")
    }

    func testLabsOffDefaultEmitsLatchOnlyAndZeroBoundaryOrSelectionStepTicks() {
        let (view, _, spy) = makeView(text: "hello world\nsecond line", trackpadHaptics: false)
        var engineSelectionSteps = 0
        view.engine.onSelectionStep = { engineSelectionSteps += 1 }

        let start = spacePoint(in: view)
        view.plane.began(id: 1, sample: TypingLogTouchSample(point: start, timestamp: now))
        now += FullKeyboardEngine.trackpadHoldDelay
        view.engine.holdSpace(forTouch: 1)
        XCTAssertEqual(spy.triggers, [.impact(0.55)])

        var x = start.x
        for _ in 0..<10 {
            now += 0.07
            x -= 15
            view.plane.moved(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: x, y: start.y - 5), timestamp: now))
        }
        view.plane.ended(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: x, y: start.y - 5), timestamp: now + 0.07))

        XCTAssertEqual(spy.triggers, [.impact(0.55)], "Labs-off default must keep movement completely silent")
        XCTAssertEqual(engineSelectionSteps, 0, "trackpad never routes through engine.onSelectionStep")
    }

    func testSymmetricWordAndNewlineCrossingsAndContractions() {
        var state = TrackpadCursor.State(
            before: "",
            after: "hello world\nnew line",
            hapticsEnabled: true,
            wrapWidth: 300,
            lineHeight: 20,
            width: { _ in 10 }
        )

        var forwardKinds: [TrackpadHapticEvent.Kind] = []
        var t: TimeInterval = 1.0
        // Sweep right across Row 0 ("hello world", 110 pt), then down to Row 1 ("new line") at x=0 and right across Row 1.
        for _ in 0..<11 {
            t += 0.06
            _ = state.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false)
            forwardKinds += state.drainHapticEvents().map(\.kind)
        }
        // Step down across '\n' to Row 1's start ("new line") so we cross '\n' first, then sweep across "new line".
        t += 0.06
        _ = state.move(by: CGVector(dx: -110, dy: 20), at: t, vertical: true)
        forwardKinds += state.drainHapticEvents().map(\.kind)
        for _ in 0..<8 {
            t += 0.06
            _ = state.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false)
            forwardKinds += state.drainHapticEvents().map(\.kind)
        }
        XCTAssertEqual(forwardKinds, [.wordBoundary, .lineBoundary, .wordBoundary])

        // Sweep backward from the end of Row 1 ("new line|") back to Row 0's start ("|hello world").
        var reverseKinds: [TrackpadHapticEvent.Kind] = []
        for _ in 0..<8 {
            t += 0.06
            _ = state.move(by: CGVector(dx: -10, dy: 0), at: t, vertical: false)
            reverseKinds += state.drainHapticEvents().map(\.kind)
        }
        t += 0.06
        _ = state.move(by: CGVector(dx: 110, dy: -20), at: t, vertical: true)
        reverseKinds += state.drainHapticEvents().map(\.kind)
        for _ in 0..<11 {
            t += 0.06
            _ = state.move(by: CGVector(dx: -10, dy: 0), at: t, vertical: false)
            reverseKinds += state.drainHapticEvents().map(\.kind)
        }
        XCTAssertEqual(reverseKinds, [.wordBoundary, .lineBoundary, .wordBoundary])

        // Contractions with straight and curly apostrophes never split mid-word.
        var contractions = TrackpadCursor.State(
            before: "",
            after: "don't we\u{2019}re go",
            hapticsEnabled: true,
            wrapWidth: 300,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var contractionKinds: [TrackpadHapticEvent.Kind] = []
        for _ in 0..<14 {
            t += 0.06
            _ = contractions.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false)
            contractionKinds += contractions.drainHapticEvents().map(\.kind)
        }
        XCTAssertEqual(contractionKinds, [.wordBoundary, .wordBoundary], "ticks only on 'we’re' and 'go', never after apostrophes")
    }

    func testUTF16MultiScalarEmojiCrossesCleanlyInFullEngine() {
        let utf16Field = TrackpadUTF16Field(text: "hi 👍🏽 there")
        let ac = AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults))
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: utf16Field, autocorrect: ac)
        engine.width = 393
        engine.clock = { [unowned self] in self.now }
        engine.trackpadSelectionState.hapticsEnabled = true
        var events: [TrackpadHapticEvent.Kind] = []
        engine.trackpadSelectionState.onHaptic = { events.append($0.kind) }
        engine.configureForField()

        let start = CGPoint(x: engine.layout.key(.space)!.frame.midX, y: engine.layout.key(.space)!.frame.midY)
        engine.touchBegan(id: 1, at: start)
        now += FullKeyboardEngine.trackpadHoldDelay
        engine.holdSpace(forTouch: 1)
        XCTAssertEqual(events, [.latch])

        // Scrub left slowly across "there", "👍🏽" (4 UTF-16 code units), and "hi" to the start wall.
        var x = start.x
        for _ in 0..<18 {
            now += 0.06
            x -= 8
            engine.touchMoved(id: 1, to: CGPoint(x: x, y: start.y), time: now)
        }
        XCTAssertEqual(utf16Field.cursor, 0)
        XCTAssertTrue(events.contains(.wordBoundary))
        XCTAssertEqual(events.filter { $0 == .wallStop }.count, 1, "single start wall stop after crossing 👍🏽")
    }

    func testWallStopFiresOnceAtStartAndEndAndRearmsOnMoveAway() {
        var state = TrackpadCursor.State(
            before: "",
            after: "hello",
            hapticsEnabled: true,
            wrapWidth: 300,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var t: TimeInterval = 10

        // Pushing left at start of text fires exactly one wallStop, with zero spam on further pushes.
        for _ in 0..<5 {
            t += 0.07
            XCTAssertEqual(state.move(by: CGVector(dx: -12, dy: 0), at: t, vertical: false), 0)
        }
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [.wallStop])

        // Move right away from start wall (appliedOffset > 0), then return to start and push left again.
        t += 0.07
        XCTAssertGreaterThan(state.move(by: CGVector(dx: 20, dy: 0), at: t, vertical: false), 0)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [])

        t += 0.07
        XCTAssertLessThan(state.move(by: CGVector(dx: -20, dy: 0), at: t, vertical: false), 0)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [], "landing at index 0 is movement, not wall impact yet")

        t += 0.07
        XCTAssertEqual(state.move(by: CGVector(dx: -10, dy: 0), at: t, vertical: false), 0)
        t += 0.07
        XCTAssertEqual(state.move(by: CGVector(dx: -10, dy: 0), at: t, vertical: false), 0)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [.wallStop], "re-armed start wall fires once")

        // Sweep to end of "hello" (50 pt) and push right multiple times: single end wallStop.
        t += 0.07
        XCTAssertEqual(state.move(by: CGVector(dx: 50, dy: 0), at: t, vertical: false), 5)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [])

        for _ in 0..<5 {
            t += 0.07
            XCTAssertEqual(state.move(by: CGVector(dx: 12, dy: 0), at: t, vertical: false), 0)
        }
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [.wallStop], "single end wall stop with zero spam")

        // Move left across 'o' (coming back past the 60 pt overshoot + 10 pt into 'o') to re-arm end wall.
        t += 0.07
        XCTAssertLessThan(state.move(by: CGVector(dx: -70, dy: 0), at: t, vertical: false), 0)
        _ = state.drainHapticEvents()

        t += 0.07
        XCTAssertGreaterThan(state.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false), 0)
        t += 0.07
        XCTAssertEqual(state.move(by: CGVector(dx: 12, dy: 0), at: t, vertical: false), 0)
        t += 0.07
        XCTAssertEqual(state.move(by: CGVector(dx: 12, dy: 0), at: t, vertical: false), 0)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [.wallStop], "re-armed end wall fires once")

        // Also verify FullKeyboardView routes .wallStop to 0.85 rigid impact intensity.
        let (view, _, spy) = makeView(text: "hi", trackpadHaptics: true)
        let start = spacePoint(in: view)
        view.plane.began(id: 9, sample: TypingLogTouchSample(point: start, timestamp: now))
        now += FullKeyboardEngine.trackpadHoldDelay
        view.engine.holdSpace(forTouch: 9)
        for step in 1...4 {
            now += 0.07
            view.plane.moved(id: 9, sample: TypingLogTouchSample(point: CGPoint(x: start.x + CGFloat(step * 12), y: start.y), timestamp: now))
        }
        XCTAssertEqual(spy.triggers, [.impact(0.55), .impact(0.85)])
    }

    func testRateFloor55msCoalescesFastSwipeWhileAllowing60msSteps() {
        let text = "one two three four five"

        // 5 ms steps (< 55 ms floor): 4 word boundaries crossed within 20 ms coalesce into 1 detent.
        var fast = TrackpadCursor.State(
            before: "",
            after: text,
            hapticsEnabled: true,
            wrapWidth: 400,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var fastEvents: [TrackpadHapticEvent] = []
        var t: TimeInterval = 50
        for _ in 0..<23 {
            t += 0.005
            _ = fast.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false)
            fastEvents += fast.drainHapticEvents()
        }
        // 23 steps * 5 ms = 115 ms total (~2 windows of 55 ms across 4 word boundaries).
        XCTAssertLessThan(fastEvents.count, 4, "fast 5 ms steps must be rate-limited below 4 boundaries")
        for pair in zip(fastEvents, fastEvents.dropFirst()) {
            XCTAssertGreaterThanOrEqual(pair.1.timestamp - pair.0.timestamp, TrackpadBoundaryDetector.minTickInterval - 1e-9)
        }

        // Ultra-fast 4-word flick in 15 ms (4 steps of 50 pt, 5 ms apart): strictly 1 detent!
        var flick = TrackpadCursor.State(
            before: "",
            after: text,
            hapticsEnabled: true,
            wrapWidth: 400,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var flickEvents: [TrackpadHapticEvent] = []
        for _ in 0..<4 {
            t += 0.005
            _ = flick.move(by: CGVector(dx: 55, dy: 0), at: t, vertical: false)
            flickEvents += flick.drainHapticEvents()
        }
        XCTAssertEqual(flickEvents.map(\.kind), [.wordBoundary], "15 ms 4-word flick coalesces into a single detent")

        // 60 ms steps (>= 55 ms floor): all 4 word starts ("two", "three", "four", "five") fire!
        var steady = TrackpadCursor.State(
            before: "",
            after: text,
            hapticsEnabled: true,
            wrapWidth: 400,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var steadyEvents: [TrackpadHapticEvent] = []
        for _ in 0..<23 {
            t += 0.060
            _ = steady.move(by: CGVector(dx: 10, dy: 0), at: t, vertical: false)
            steadyEvents += steady.drainHapticEvents()
        }
        XCTAssertEqual(steadyEvents.map(\.kind), [.wordBoundary, .wordBoundary, .wordBoundary, .wordBoundary])
    }

    func testDeadband175ptBlocksMicroJitterAndSameBoundaryWobble() {
        // In "hello world" with 10 pt characters, boundary 6 (' ' -> 'w') flips at midpoint x = 55.0 pt.
        var state = TrackpadCursor.State(
            before: "hello",
            after: " world",
            hapticsEnabled: true,
            wrapWidth: 300,
            lineHeight: 20,
            width: { _ in 10 }
        )
        var t: TimeInterval = 20

        // Move from x = 50.0 to x = 56.70 (+1.70 pt past midpoint 55.0, strictly inside 1.75 pt deadband),
        // then oscillate 20 times between 53.30 and 56.70: zero ticks!
        t += 0.07
        _ = state.move(by: CGVector(dx: 6.70, dy: 0), at: t, vertical: false)
        for i in 0..<20 {
            t += 0.07
            let dx: CGFloat = i.isMultiple(of: 2) ? -3.40 : 3.40
            _ = state.move(by: CGVector(dx: dx, dy: 0), at: t, vertical: false)
        }
        XCTAssertEqual(state.drainHapticEvents(), [], "oscillating within ±1.70 pt (< 1.75 pt deadband) must never tick")

        // Advance past 55.0 + 1.75 = 56.75 pt (currently at 56.70, add +0.20 -> 56.90): fires once!
        t += 0.07
        _ = state.move(by: CGVector(dx: 0.20, dy: 0), at: t, vertical: false)
        XCTAssertEqual(state.drainHapticEvents().map(\.kind), [.wordBoundary])

        // Wobble ±3.0 pt across 55.0 (56.90 <-> 52.50, flipping cursor 6 <-> 5 without ever reaching 7):
        // anti-bounce latch suppresses duplicate ticks!
        for i in 0..<10 {
            t += 0.07
            let dx: CGFloat = i.isMultiple(of: 2) ? -4.40 : 4.40
            _ = state.move(by: CGVector(dx: dx, dy: 0), at: t, vertical: false)
        }
        XCTAssertEqual(state.drainHapticEvents(), [], "wobbling across the same boundary without advancing 1 char stays silent")
    }

    func testFullAccessFalseAndHapticsFalseStayCompletelySilent() {
        for (fullAccess, haptics) in [(false, true), (true, false), (false, false)] {
            let (view, _, spy) = makeView(
                text: "hello world",
                hasFullAccess: fullAccess,
                haptics: haptics,
                trackpadHaptics: true
            )
            let start = spacePoint(in: view)
            view.plane.began(id: 1, sample: TypingLogTouchSample(point: start, timestamp: now))
            now += FullKeyboardEngine.trackpadHoldDelay
            view.engine.holdSpace(forTouch: 1)
            for step in 1...8 {
                now += 0.07
                view.plane.moved(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: start.x - CGFloat(step * 12), y: start.y), timestamp: now))
            }
            view.plane.ended(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: start.x - 96, y: start.y), timestamp: now + 0.07))

            XCTAssertEqual(spy.triggers, [], "fullAccess=\(fullAccess) haptics=\(haptics) must trigger 0 haptics")
            XCTAssertEqual(spy.prepareCount, 0, "fullAccess=\(fullAccess) haptics=\(haptics) must call prepare() 0 times")
            XCTAssertFalse(view.trackpadHaptics.hasAllocatedLatchGenerator)
        }
    }

    func testPrepareLifecycleCapAndZeroIdleGeneratorAllocationOnAllExitPaths() {
        // 1. Verify cap <= 3 unfired movement warmups at >= 1.0 s spacing.
        let (view, _, spy) = makeView(text: String(repeating: "a", count: 80), trackpadHaptics: true)
        let start = spacePoint(in: view)
        view.plane.began(id: 1, sample: TypingLogTouchSample(point: start, timestamp: now))
        now += FullKeyboardEngine.trackpadHoldDelay
        view.engine.holdSpace(forTouch: 1)
        let preparesAtLatch = spy.prepareCount
        XCTAssertEqual(preparesAtLatch, 2, "latch prepares impact + selection once")

        // Glide within a single long word ("aaaa...") for 8 seconds at 0.5 s intervals (no boundary crossed).
        var x = start.x
        for _ in 0..<16 {
            now += 0.5
            x -= 1
            view.plane.moved(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: x, y: start.y), timestamp: now))
        }
        XCTAssertEqual(view.trackpadHaptics.warmupsSinceTrigger, 3, "capped at 3 unfired warmups")
        XCTAssertEqual(spy.prepareCount - preparesAtLatch, 6, "3 warmups * (selection + impact) = 6 prepare calls across 8 s")
        view.plane.ended(id: 1, sample: TypingLogTouchSample(point: CGPoint(x: x, y: start.y), timestamp: now + 0.1))

        // 2. Verify real UIKitTrackpadHapticDriver lazy allocation & immediate nil teardown on all 4 exit paths.
        let realModel = KeyboardViewModel()
        realModel.hasFullAccess = true
        let realField = FixtureTextTarget(text: "hello world")
        let realView = FullKeyboardView(model: realModel, target: realField)
        realView.frame = CGRect(x: 0, y: 0, width: 393, height: 262)
        realView.layoutIfNeeded()
        realView.allowsHaptics = { true }
        let realStart = spacePoint(in: realView)

        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "0 B allocated at rest")

        // Exit (a): touchEnded
        realView.plane.began(id: 10, sample: TypingLogTouchSample(point: realStart, timestamp: 1))
        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "still unallocated at 0 ms touch-down")
        realView.engine.holdSpace(forTouch: 10)
        XCTAssertTrue(realView.trackpadHaptics.hasAllocatedLatchGenerator, "allocated on 350 ms latch")
        realView.plane.ended(id: 10, sample: TypingLogTouchSample(point: realStart, timestamp: 2))
        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "released on lift")

        // Exit (b): touchCancelled
        realView.plane.began(id: 11, sample: TypingLogTouchSample(point: realStart, timestamp: 3))
        realView.engine.holdSpace(forTouch: 11)
        XCTAssertTrue(realView.trackpadHaptics.hasAllocatedLatchGenerator)
        realView.plane.cancelled(id: 11, sample: TypingLogTouchSample(point: realStart, timestamp: 4))
        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "released on touchCancelled")

        // Exit (c): cancelAllTouches
        realView.plane.began(id: 12, sample: TypingLogTouchSample(point: realStart, timestamp: 5))
        realView.engine.holdSpace(forTouch: 12)
        XCTAssertTrue(realView.trackpadHaptics.hasAllocatedLatchGenerator)
        realView.plane.cancelAllTouches()
        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "released on cancelAllTouches")

        // Exit (d): prepareForField
        realView.plane.began(id: 13, sample: TypingLogTouchSample(point: realStart, timestamp: 6))
        realView.engine.holdSpace(forTouch: 13)
        XCTAssertTrue(realView.trackpadHaptics.hasAllocatedLatchGenerator)
        realView.prepareForField()
        XCTAssertFalse(realView.trackpadHaptics.hasAllocatedLatchGenerator, "released on prepareForField")
    }

    func testLaggingHostAndAsyncCatchUpEmitZeroPhantomTicksOrWalls() {
        // 1. Direct catchUp + settle rebase emits zero ticks even when prepending earlier lines.
        var state = TrackpadCursor.State(
            before: "Lin",
            after: "e two",
            hapticsEnabled: true,
            wrapWidth: 300,
            lineHeight: 20,
            width: { _ in 10 }
        )
        XCTAssertEqual(state.move(by: CGVector(dx: 0, dy: -25), at: 0), -4)
        XCTAssertEqual(state.drainHapticEvents(), [], "probing past known rows emits zero ticks")
        XCTAssertTrue(state.catchUp(before: "Line one", after: "", width: { _ in 10 }))
        XCTAssertEqual(state.drainHapticEvents(), [], "catchUp rebase emits zero ticks")
        _ = state.settle(at: 0.02)
        XCTAssertEqual(state.drainHapticEvents(), [], "settle emits zero ticks")

        // 2. LaggingField (.nothing and .empty) with hidden context must never false-fire wallStop.
        for lag in [LaggingField.Lag.nothing, .empty] {
            let field = LaggingField(text: "hello world")
            field.lag = lag
            let ac = AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults))
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: field, autocorrect: ac)
            engine.width = 393
            engine.clock = { [unowned self] in self.now }
            engine.trackpadSelectionState.hapticsEnabled = true
            var events: [TrackpadHapticEvent.Kind] = []
            engine.trackpadSelectionState.onHaptic = { events.append($0.kind) }
            engine.configureForField()

            let start = CGPoint(x: engine.layout.key(.space)!.frame.midX, y: engine.layout.key(.space)!.frame.midY)
            engine.touchBegan(id: 1, at: start)
            now += FullKeyboardEngine.trackpadHoldDelay
            engine.holdSpace(forTouch: 1)
            for step in 1...4 {
                now += 0.07
                engine.touchMoved(id: 1, to: CGPoint(x: start.x - CGFloat(step * 15), y: start.y), time: now)
            }
            for step in 1...4 {
                now += 0.07
                engine.touchMoved(id: 1, to: CGPoint(x: start.x + CGFloat(step * 15), y: start.y), time: now)
            }
            engine.touchEnded(id: 1, at: start)
            XCTAssertEqual(events, [.latch], "lag=\(lag) hidden proxy must never false-fire wallStop")
        }
    }
}
