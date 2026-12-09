import UIKit
import XCTest
@testable import HEX

/// Real-thumb adversarial and async-UI regression gate for the English iOS keyboard.
///
/// Guards against the regression classes introduced by `c81acad33` and fixed in `#3664`:
/// 1. Cross-row adjacent QWERTY tap-cost collapse at key centers and lower-half thumb landings
///    (`dy = +0.15 * keyHeight`), plus real-world 1-slip and 2-slip dead-center typos.
/// 2. Async `.background` suggestion-strip flashing (intermediate 1-slot `[keepLiteral]` wipes),
///    stale carried-over tail pill taps while a search is in flight, and `continuationCache`
///    cold misses on fast two-thumb rollover border taps.
/// 3. Mid-word `rowTwoSlideToSpace` downward-drift splits (and accidental `DoubleSpacePeriod`),
///    mid-word two-thumb swipe-rollover space injections up to `1.6x` pitch, and lowercase
///    common-word typos/glides hijacking into strongly capitalised (`>= 90%`) proper nouns.
/// 4. Conversational and multi-slip unknown-token near-misses surfacing in the suggestion strip
///    without auto-replacing on space.
///
/// Runs both in standard `HEXMobileTests` CI suites and automatically during
/// `ios/scripts/typing-gate.py run ... en`.
@MainActor
final class RealThumbGateTests: XCTestCase {
    private var savedSystemMajorVersion = 0
    private var suiteName: String!
    private var defaults: UserDefaults!

    override func setUp() async throws {
        savedSystemMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
        suiteName = "RealThumbGateTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = savedSystemMajorVersion
        defaults.removePersistentDomain(forName: suiteName)
    }

    // MARK: - Helpers

    private func makeEngine(
        context: String = "",
        width: CGFloat = 402,
        execution: SuggestionWorker.Execution = .immediate,
        autocapitalization: UITextAutocapitalizationType = .none,
        model: TypingDecoderModel? = nil,
        step: TimeInterval = 0.08
    ) throws -> (target: FixtureTextTarget, engine: FullKeyboardEngine, model: TypingDecoderModel) {
        let resolvedModel = try model ?? XCTUnwrap(TypingDecoderModel.bundled("en"))
        let target = FixtureTextTarget(text: context)
        target.autocapitalizationType = autocapitalization
        let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
        ac.contextModel = resolvedModel
        ac.decoder = TypingDecoder(model: resolvedModel)
        let engine = FullKeyboardEngine(suggestionExecution: execution, target: target, autocorrect: ac)
        engine.width = width
        engine.letterOdds = resolvedModel
        var now: TimeInterval = 1_000.0
        engine.clock = {
            now += step
            return now
        }
        engine.configureForField()
        return (target, engine, resolvedModel)
    }

    private func makeSwipePlane(
        context: String = "",
        width: CGFloat = 402,
        autocapitalization: UITextAutocapitalizationType = .none,
        model: TypingDecoderModel? = nil,
        step: TimeInterval = 0.08
    ) throws -> (target: FixtureTextTarget, plane: KeyboardKeyPlaneView, model: TypingDecoderModel) {
        let (target, engine, resolvedModel) = try makeEngine(
            context: context,
            width: width,
            execution: .immediate,
            autocapitalization: autocapitalization,
            model: model,
            step: step
        )
        let plane = KeyboardKeyPlaneView(engine: engine)
        plane.swipe = SwipeTyping(engine: engine, model: resolvedModel)
        return (target, plane, resolvedModel)
    }

    private func tapCentered(_ text: String, on engine: FullKeyboardEngine, id: Int = 1) throws {
        for ch in text {
            let kind: KeyKind = ch == " " ? .space : .character(String(ch))
            let frame = try XCTUnwrap(engine.layout.key(kind), "missing key \(kind)").frame
            let pt = CGPoint(x: frame.midX, y: frame.midY)
            engine.touchBegan(id: id, at: pt)
            engine.touchEnded(id: id, at: pt)
        }
    }

    private func tapCentered(_ kind: KeyKind, on plane: KeyboardKeyPlaneView, id: Int, at timestamp: TimeInterval) throws {
        let frame = try XCTUnwrap(plane.engine.layout.key(kind), "missing key \(kind)").frame
        let pt = CGPoint(x: frame.midX, y: frame.midY)
        plane.began(id: id, sample: TypingLogTouchSample(point: pt, timestamp: timestamp))
        plane.ended(id: id, sample: TypingLogTouchSample(point: pt, timestamp: timestamp + 0.03))
    }

    private func drainStrip(on engine: FullKeyboardEngine) async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            engine.suggestionWorker.queue.async {
                Task { @MainActor in
                    await Task.yield()
                    continuation.resume()
                }
            }
        }
    }

    private func swipeWord(_ word: String, on plane: KeyboardKeyPlaneView, id: Int, startTime: TimeInterval) {
        let points = SwipePath.through(word, keys: plane.engine.swipeKeys)
        guard let first = points.first, let last = points.last else { return }
        var t = startTime
        plane.began(id: id, sample: TypingLogTouchSample(point: first, timestamp: t))
        for pt in points.dropFirst() {
            t += 0.012
            plane.moved(id: id, sample: TypingLogTouchSample(point: pt, timestamp: t))
        }
        plane.ended(id: id, sample: TypingLogTouchSample(point: last, timestamp: t + 0.012))
    }

    // MARK: - Check 1: Cross-row neighbor-center & lower-half slip matrix

    func testCrossRowAdjacentMatrixCenterAndLowerHalfLandings() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let p = TypingDecoder.Parameters.tuned(for: "en")
        let rows: [[Character]] = [Array("qwertyuiop"), Array("asdfghjkl"), Array("zxcvbnm")]
        var rowOf: [Character: Int] = [:]
        for (r, row) in rows.enumerated() {
            for ch in row { rowOf[ch] = r }
        }

        for width in [CGFloat(393), CGFloat(402)] {
            let layout = KeyboardLayout(width: width)
            let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
            let sx = Double(keys.pitch.width) * p.sigmaX
            let sy = Double(keys.pitch.height) * p.sigmaY

            var totalPairs = 0
            var downwardPairs = 0
            var upwardPairs = 0

            for (from, fromCenter) in keys.centres {
                guard let r0 = rowOf[from] else { continue }
                let fromKey = try XCTUnwrap(layout.key(.character(String(from))))
                let fromCode = Int(try XCTUnwrap(model.codes[from]))
                let dyOffset = 0.15 * fromKey.frame.height
                let lowPt = CGPoint(x: fromCenter.x, y: fromCenter.y + dyOffset)
                let highPt = CGPoint(x: fromCenter.x, y: fromCenter.y - dyOffset)
                XCTAssertTrue(fromKey.frame.contains(lowPt), "width \(width): lowPt outside '\(from)' frame")
                XCTAssertTrue(fromKey.frame.contains(highPt), "width \(width): highPt outside '\(from)' frame")

                let matrix = try XCTUnwrap(
                    TypingDecoder.tapCostMatrix(taps: [fromCenter, lowPt, highPt], model: model, keys: keys, parameters: p)
                )
                let centerRow = matrix[0]
                let lowRow = matrix[1]
                let highRow = matrix[2]

                XCTAssertEqual(centerRow[fromCode], 0, accuracy: 1e-12, "width \(width): '\(from)' center self-cost")
                XCTAssertEqual(lowRow[fromCode], 0, accuracy: 1e-12, "width \(width): '\(from)' lower-half self-cost")
                XCTAssertEqual(highRow[fromCode], 0, accuracy: 1e-12, "width \(width): '\(from)' upper-half self-cost")

                for (to, toCenter) in keys.centres {
                    guard let r1 = rowOf[to], abs(r0 - r1) == 1 else { continue }
                    let normDX = abs(fromCenter.x - toCenter.x) / keys.pitch.width
                    guard normDX <= 0.55 else { continue }
                    let toCode = Int(try XCTUnwrap(model.codes[to]))
                    let centerCost = centerRow[toCode]
                    let lowCost = lowRow[toCode]
                    let highCost = highRow[toCode]

                    // 1. Exact neighbor center stays within maxTapCost for all 50 directed cross-row pairs.
                    XCTAssertLessThanOrEqual(
                        centerCost, p.maxTapCost,
                        "width \(width): \(from)->\(to) center cost \(centerCost) > maxTapCost \(p.maxTapCost)"
                    )

                    // 2. Lower-half landing (dy = +0.15 * keyHeight) matches isotropic Gaussian budget
                    //    (a swipe-fitted narrow sigmaY like en.hxkg blows right past this budget).
                    let dx = Double(lowPt.x - toCenter.x) / sx
                    let dyTo = Double(lowPt.y - toCenter.y) / sy
                    let dySelf = Double(dyOffset) / sy
                    let expectedLow = 0.5 * (dx * dx + dyTo * dyTo) - 0.5 * (dySelf * dySelf)
                    XCTAssertEqual(
                        lowCost, expectedLow, accuracy: 1e-9,
                        "width \(width): \(from)->\(to) lower-half cost drifted from isotropic Gaussian"
                    )

                    if r1 > r0 {
                        // Moving lower on `from` moves closer to row below: strictly below maxTapCost and centerCost.
                        XCTAssertLessThanOrEqual(
                            lowCost, p.maxTapCost,
                            "width \(width): \(from)->\(to) lower-half cost \(lowCost) > maxTapCost"
                        )
                        XCTAssertLessThan(lowCost, centerCost, "width \(width): \(from)->\(to) lower-half should cheapen downward slip")
                        downwardPairs += 1
                    } else {
                        // Moving lower on `from` shifts away from row above: bounded smoothly without collapse.
                        XCTAssertLessThanOrEqual(
                            lowCost, p.maxTapCost + 2.0,
                            "width \(width): \(from)->\(to) lower-half upward cost \(lowCost) collapsed past budget"
                        )
                        // Symmetrically, upper-half landing keeps every upward cross-row pair within maxTapCost.
                        XCTAssertLessThanOrEqual(
                            highCost, p.maxTapCost,
                            "width \(width): \(from)->\(to) upper-half cost \(highCost) > maxTapCost"
                        )
                        XCTAssertLessThan(highCost, centerCost, "width \(width): \(from)->\(to) upper-half should cheapen upward slip")
                        upwardPairs += 1
                    }
                    totalPairs += 1
                }
            }

            // 36 row-0 <-> row-1 + 14 row-1 <-> row-2 = 50 directed cross-row adjacent pairs.
            XCTAssertEqual(totalPairs, 50, "width \(width): expected all 50 directed cross-row QWERTY pairs")
            XCTAssertEqual(downwardPairs, 25, "width \(width): expected 25 downward cross-row pairs")
            XCTAssertEqual(upwardPairs, 25, "width \(width): expected 25 upward cross-row pairs")
        }

        // SwipeDecoder retains en.hxkg Gaussians while tap decoding remains isotropic.
        XCTAssertNotNil(SwipeDecoder(model: model).keyGaussians)
    }

    func testCuratedCrossRowOneAndTwoSlipTyposAtDeadCenter() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        // 1-slip and 2-slip dead-center typos verified to auto-correct cleanly on space.
        // (Double cross-row 'defjnjtely' stays strip-only near-miss: covered in Check 4.)
        let cases: [(typed: String, expected: String)] = [
            ("everythjnf", "everything"),
            ("workjnf", "working"),
            ("mornjnf", "morning"),
            ("versikn", "version"),
            ("thjnk", "think"),
            ("workjng", "working"),
            ("mornjng", "morning"),
            ("questjon", "question"),
            ("defjnitely", "definitely"),
            ("problwm", "problem"),
            ("tomkrrow", "tomorrow"),
            ("yesterdsy", "yesterday"),
        ]

        for (typed, expected) in cases {
            let (target, engine, _) = try makeEngine(model: model, step: 0.1)
            try tapCentered(typed + " ", on: engine)
            XCTAssertEqual(
                target.text, expected + " ",
                "dead-center typo '\(typed)' should auto-correct to '\(expected)', got '\(target.text)'"
            )
        }
    }

    func testCrossRowSlipsWithLowerHalfThumbLandingAutoCorrect() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        // Downward cross-row intended targets tapped on the lower half (dy = +0.15 * keyHeight)
        // of the row-above neighbor key.
        let realCases: [(typed: String, slippedIndices: Set<Int>, expected: String)] = [
            ("enouyh", [4], "enough"),        // row 0 'y' (+0.15h) -> row 1 'g'
            ("woried", [3], "worked"),        // row 0 'i' (+0.15h) -> row 1 'k'
            ("difrerent", [3], "different"),  // row 0 'r' (+0.15h) -> row 1 'f'
            ("prohlem", [3], "problem"),      // row 1 'h' (+0.15h) -> row 2 'b'
            ("mornijg", [5], "morning"),      // row 1 'j' (+0.15h) -> row 2 'n'
            ("versioj", [6], "version"),      // row 1 'j' (+0.15h) -> row 2 'n'
        ]

        for (typed, slipped, expected) in realCases {
            let (target, engine, _) = try makeEngine(model: model, step: 0.1)
            for (idx, ch) in typed.enumerated() {
                let frame = try XCTUnwrap(engine.layout.key(.character(String(ch)))).frame
                let dy: CGFloat = slipped.contains(idx) ? 0.15 * frame.height : 0
                let pt = CGPoint(x: frame.midX, y: frame.midY + dy)
                engine.touchBegan(id: 1, at: pt)
                engine.touchEnded(id: 1, at: pt)
            }
            try tapCentered(" ", on: engine)
            XCTAssertEqual(
                target.text, expected + " ",
                "lower-half cross-row slip '\(typed)' should auto-correct to '\(expected)', got '\(target.text)'"
            )
        }
    }

    // MARK: - Check 2: Async `.background` strip-stability invariant

    func testAsyncBackgroundMultiWordSentencesNeverBlankSuggestionTail() async throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let sentences: [(typed: String, expected: String, alwaysHasFreshTail: Bool)] = [
            ("please check the new version tomorrow morning ", "please check the new version tomorrow morning ", true),
            ("i think everything works really well ", "I think everything works really well ", false),
            ("we have a quick question about the keyboard ", "we have a quick question about the keyboard ", false),
            ("thjnk about workjng on everythjnf today ", "think about working on everything today ", false),
        ]

        // Test both settled per-keystroke pacing (every placeholder + fresh publish observed)
        // and rapid burst pacing (2 letters typed back-to-back while worker work is in flight).
        for burstSize in [1, 2] {
            for (typed, expected, alwaysHasFreshTail) in sentences {
                let (target, engine, _) = try makeEngine(execution: .background, model: model, step: 0.08)
                XCTAssertGreaterThan(engine.suggestions.count, 1, "sentence starters should populate tail slots")

                var currentWord = ""
                var hadTailBeforeKey = false
                var isFinalLetterOfWord = false
                var inFlight = false
                var keySnapshots: [[KeyboardSuggestion]] = []
                var placeholderViolations: [String] = []
                var flashViolations: [String] = []
                var strictViolations: [String] = []
                var lastSnapshot = engine.suggestions

                engine.onChange = { [weak engine] in
                    guard let engine else { return }
                    let snap = engine.suggestions
                    guard snap != lastSnapshot else { return }
                    lastSnapshot = snap
                    guard !currentWord.isEmpty else { return }
                    keySnapshots.append(snap)
                    let isLiteralOnly = snap.count == 1 && snap.first?.kind == .keepLiteral
                    if isLiteralOnly && inFlight && hadTailBeforeKey {
                        placeholderViolations.append(
                            "burst=\(burstSize) word='\(currentWord)' snap=\(snap.map(\.displayText))"
                        )
                    }
                    if isLiteralOnly && alwaysHasFreshTail && hadTailBeforeKey {
                        // A populated tail may only collapse once the word is finished and the
                        // single literal is that completed word; any other mid-word 1-slot frame
                        // is the flicker regression.
                        let literal = snap.first?.replacement ?? ""
                        let wordCompleted = isFinalLetterOfWord
                            && literal.compare(currentWord, options: .caseInsensitive) == .orderedSame
                        if !wordCompleted {
                            strictViolations.append(
                                "burst=\(burstSize) word='\(currentWord)' final=\(isFinalLetterOfWord) "
                                    + "inFlight=\(inFlight) snap=\(snap.map(\.displayText))"
                            )
                        }
                    }
                }

                var lettersSinceDrain = 0
                let word = Array(typed)
                for (index, ch) in word.enumerated() {
                    if ch == " " {
                        currentWord = ""
                        hadTailBeforeKey = false
                        keySnapshots = []
                        lettersSinceDrain = 0
                        try tapCentered(" ", on: engine)
                        await drainStrip(on: engine)
                        lastSnapshot = engine.suggestions
                        continue
                    }

                    // Whenever slots 1-2 are populated right before a mid-word keystroke,
                    // the synchronous placeholder must carry them without flashing to [keepLiteral].
                    hadTailBeforeKey = engine.suggestions.count > 1
                    keySnapshots = [engine.suggestions]
                    currentWord.append(ch)
                    isFinalLetterOfWord = index == word.count - 1 || word[index + 1] == " "
                    let frame = try XCTUnwrap(engine.layout.key(.character(String(ch)))).frame
                    let pt = CGPoint(x: frame.midX, y: frame.midY)
                    inFlight = true
                    engine.touchBegan(id: 1, at: pt)
                    engine.touchEnded(id: 1, at: pt)
                    if hadTailBeforeKey {
                        XCTAssertGreaterThan(
                            engine.suggestions.count, 1,
                            "burst=\(burstSize) word='\(currentWord)': synchronous placeholder blanked tail"
                        )
                    }
                    inFlight = false
                    lettersSinceDrain += 1
                    if lettersSinceDrain >= burstSize {
                        await drainStrip(on: engine)
                        // Detect any transient (>1) -> (1 [keepLiteral]) -> (>1) flash within this keystroke.
                        if keySnapshots.count >= 3 {
                            for i in 1..<(keySnapshots.count - 1) {
                                let mid = keySnapshots[i]
                                if keySnapshots[i - 1].count > 1
                                    && mid.count == 1 && mid.first?.kind == .keepLiteral
                                    && keySnapshots[i + 1].count > 1 {
                                    flashViolations.append("burst=\(burstSize) word='\(currentWord)' flashed to [keepLiteral]")
                                }
                            }
                        }
                        lettersSinceDrain = 0
                    }
                }

                XCTAssertTrue(
                    placeholderViolations.isEmpty,
                    "in-flight 1-slot [keepLiteral] strip flashes:\n\(placeholderViolations.joined(separator: "\n"))"
                )
                XCTAssertTrue(
                    flashViolations.isEmpty,
                    "transient (>1 -> [keepLiteral] -> >1) flashes:\n\(flashViolations.joined(separator: "\n"))"
                )
                XCTAssertTrue(
                    strictViolations.isEmpty,
                    "unexpected 1-slot [keepLiteral] frames on completion-rich sentence:\n\(strictViolations.joined(separator: "\n"))"
                )
                XCTAssertEqual(target.text, expected, "burst=\(burstSize): async background text mismatch")
            }
        }
    }

    func testAsyncBackgroundRejectsStaleCarriedTailTapsWhileInFlightThenAcceptsFreshTail() async throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let (target, engine, _) = try makeEngine(execution: .background, model: model, step: 0.08)

        for ch in "ever" {
            try tapCentered(String(ch), on: engine)
            await drainStrip(on: engine)
        }
        let initialTail = Array(engine.suggestions.dropFirst())
        XCTAssertFalse(initialTail.isEmpty, "expected populated tail slots after 'ever'")

        // Block the background suggestion worker to simulate an in-flight decode.
        let release = DispatchSemaphore(value: 0)
        let blocked = expectation(description: "suggestion worker blocked")
        engine.suggestionWorker.submit({
            blocked.fulfill()
            release.wait()
            return 0
        }, completion: { _ in })
        await fulfillment(of: [blocked], timeout: 5)
        var released = false
        defer { if !released { release.signal() } }

        // Type 'y' while worker is blocked: slot 0 updates to "every", previous tail stays visually held.
        try tapCentered("y", on: engine)
        XCTAssertEqual(target.text, "every")
        XCTAssertEqual(engine.suggestions.first?.replacement, "every")
        XCTAssertEqual(engine.suggestions.first?.kind, .keepLiteral)
        for stale in initialTail {
            XCTAssertTrue(engine.suggestions.dropFirst().contains(stale), "tail pill '\(stale.displayText)' should remain held")
            engine.acceptSuggestion(stale)
            XCTAssertEqual(target.text, "every", "tapping stale carried tail pill '\(stale.displayText)' corrupted buffer")
        }

        // Type another letter ('t') while worker is still blocked: stale tail pills must stay ignored.
        try tapCentered("t", on: engine)
        XCTAssertEqual(target.text, "everyt")
        XCTAssertEqual(engine.suggestions.first?.replacement, "everyt")
        for stale in initialTail {
            engine.acceptSuggestion(stale)
            XCTAssertEqual(target.text, "everyt", "second-keystroke stale tail tap '\(stale.displayText)' corrupted buffer")
        }

        // Release worker and drain: fresh suggestions publish and become safely tappable again.
        release.signal()
        released = true
        await drainStrip(on: engine)
        let freshTail = try XCTUnwrap(engine.suggestions.dropFirst().first, "expected fresh tail after worker drains")
        engine.acceptSuggestion(freshTail)
        XCTAssertEqual(target.text, freshTail.replacement + " ", "fresh tail pill should replace 'everyt' once published")
    }

    func testAsyncBackgroundRolloverBorderTapsKeepContinuationCachePopulated() async throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let pairs: [(first: String, second: String, neighborSide: CGFloat)] = [
            // Hold 't', press 1 pt left of 'h' hitFrame (inside 'g'): 'th' dominates 'tg'.
            ("t", "h", -1),
            // Hold 'q', press 1 pt left of 'u' hitFrame (inside 'y'): 'qu' dominates 'qy'.
            ("q", "u", -1),
            // Hold 'w', press 1 pt left of 'h' hitFrame (inside 'g'): 'wh' dominates 'wg'.
            ("w", "h", -1),
            // Hold 's', press 1 pt left of 'h' hitFrame (inside 'g'): 'sh' dominates 'sg'.
            ("s", "h", -1),
        ]

        for (first, second, borderOffset) in pairs {
            let (_, engine, _) = try makeEngine(execution: .background, model: model, step: 0.04)

            // Block the background worker so only synchronous on-demand continuation population can answer.
            let release = DispatchSemaphore(value: 0)
            let blocked = expectation(description: "worker blocked for \(first)->\(second)")
            engine.suggestionWorker.submit({
                blocked.fulfill()
                release.wait()
                return 0
            }, completion: { _ in })
            await fulfillment(of: [blocked], timeout: 5)
            defer { release.signal() }

            let k1 = try XCTUnwrap(engine.layout.key(.character(first)))
            let k2 = try XCTUnwrap(engine.layout.key(.character(second)))
            let p1 = CGPoint(x: k1.frame.midX, y: k1.frame.midY)
            let borderX = borderOffset < 0 ? k2.hitFrame.minX + borderOffset : k2.hitFrame.maxX + borderOffset
            let p2 = CGPoint(x: borderX, y: k2.frame.midY)

            engine.touchBegan(id: 1, at: p1)
            engine.touchBegan(id: 2, at: p2)

            XCTAssertNotNil(
                engine.continuationCache,
                "\(first)->\(second): continuationCache must populate synchronously on rollover border tap"
            )
            XCTAssertNotNil(
                engine.continuationMass(model),
                "\(first)->\(second): continuationMass must be non-nil immediately after rollover border tap"
            )
            XCTAssertEqual(
                engine.touches[2]?.key.character, second,
                "\(first)->\(second): letterOdds should bias border tap to '\(second)'"
            )

            engine.touchEnded(id: 1, at: p1)
            engine.touchEnded(id: 2, at: p2)
        }
    }

    // MARK: - Check 3: Mid-word space-split, swipe-rollover & proper-noun resilience

    func testMidWordRowTwoDownwardDriftNeverSplitsWordOrInsertsDoubleSpacePeriod() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let rowTwoTargets: Set<Character> = ["c", "v", "b", "n"]
        let words = [
            "recommendations",
            "everything",
            "version",
            "keyboard",
            "convenience",
            "convincing",
            "environment",
            "abandonment",
        ]

        for drift in [CGFloat(8), CGFloat(10), CGFloat(12)] {
            for word in words {
                let (field, plane, _) = try makeSwipePlane(model: model, step: 0.08)
                var t: TimeInterval = 10.0
                var touchID = 1
                var driftedCount = 0

                for (idx, ch) in word.enumerated() {
                    let key = try XCTUnwrap(plane.engine.layout.key(.character(String(ch))))
                    if idx > 0 && rowTwoTargets.contains(ch) {
                        let start = CGPoint(x: key.frame.midX, y: key.frame.maxY - 3)
                        let end = CGPoint(x: start.x, y: start.y + drift)
                        XCTAssertEqual(
                            plane.engine.layout.hitTest(end)?.kind, .space,
                            "drift \(drift) pt off '\(ch)' in '\(word)' must actually enter the space hit band"
                        )
                        plane.began(id: touchID, sample: TypingLogTouchSample(point: start, timestamp: t))
                        plane.moved(id: touchID, sample: TypingLogTouchSample(point: end, timestamp: t + 0.02))
                        XCTAssertEqual(
                            plane.engine.touches[touchID]?.key.kind, .character(String(ch)),
                            "drift \(drift) pt off '\(ch)' mid-word in '\(word)' must stay '\(ch)'"
                        )
                        plane.ended(id: touchID, sample: TypingLogTouchSample(point: end, timestamp: t + 0.04))
                        driftedCount += 1
                    } else {
                        try tapCentered(.character(String(ch)), on: plane, id: touchID, at: t)
                    }
                    touchID += 1
                    // Fast 80 ms cadence is well within DoubleSpacePeriod's threshold.
                    t += 0.08
                }

                XCTAssertGreaterThan(driftedCount, 0, "word '\(word)' must exercise at least one mid-word row-2 drift")
                XCTAssertFalse(field.text.contains(" "), "drift \(drift) pt split '\(word)' into '\(field.text)'")
                XCTAssertFalse(field.text.contains(". "), "drift \(drift) pt triggered DoubleSpacePeriod in '\(word)': '\(field.text)'")
                XCTAssertEqual(field.text, word, "drift \(drift) pt mutated '\(word)' to '\(field.text)'")
            }
        }

        // Positive control: a deliberate downward slide onto the space bar still inserts a space.
        let (field, plane, _) = try makeSwipePlane(model: model, step: 0.08)
        try tapCentered(.character("c"), on: plane, id: 1, at: 1.0)
        try tapCentered(.character("a"), on: plane, id: 2, at: 1.08)
        let b = try XCTUnwrap(plane.engine.layout.key(.character("b")))
        let space = try XCTUnwrap(plane.engine.layout.key(.space))
        let start = CGPoint(x: b.frame.midX, y: b.frame.maxY - 3)
        let deliberate = CGPoint(x: start.x, y: space.frame.minY + 12)
        plane.began(id: 3, sample: TypingLogTouchSample(point: start, timestamp: 1.16))
        plane.moved(id: 3, sample: TypingLogTouchSample(point: deliberate, timestamp: 1.20))
        plane.ended(id: 3, sample: TypingLogTouchSample(point: deliberate, timestamp: 1.24))
        XCTAssertEqual(field.text, "ca ", "deliberate slide into space bar must still type space")
    }

    func testMidWordFastTwoThumbRolloversUpTo1_6xPitchNeverInjectSwipeWord() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let rollCases: [(prefix: String, startKey: String, direction: CGFloat)] = [
            ("re", "a", 1),
            ("ev", "e", 1),
            ("ke", "i", 1),
            ("co", "t", 1),
            ("in", "c", 1),
            ("pr", "o", -1),
        ]

        // 1. Mid-word single-finger fast drags up to 1.6x pitch stay below 1.65x swipe promotion.
        for factor in [CGFloat(1.1), CGFloat(1.35), CGFloat(1.5), CGFloat(1.6)] {
            for (prefix, startKey, dir) in rollCases {
                let (field, plane, _) = try makeSwipePlane(model: model, step: 0.06)
                var t: TimeInterval = 5.0
                var id = 1
                for ch in prefix {
                    try tapCentered(.character(String(ch)), on: plane, id: id, at: t)
                    id += 1
                    t += 0.06
                }
                let key = try XCTUnwrap(plane.engine.layout.key(.character(startKey)))
                let pitch = plane.engine.layout.swipePitch
                let p0 = CGPoint(x: key.frame.midX, y: key.frame.midY)
                let pMid = CGPoint(x: p0.x + dir * pitch * factor * 0.5, y: p0.y)
                let pEnd = CGPoint(x: p0.x + dir * pitch * factor, y: p0.y)

                plane.began(id: id, sample: TypingLogTouchSample(point: p0, timestamp: t))
                plane.moved(id: id, sample: TypingLogTouchSample(point: pMid, timestamp: t + 0.025))
                plane.moved(id: id, sample: TypingLogTouchSample(point: pEnd, timestamp: t + 0.05))
                XCTAssertFalse(
                    plane.swipe?.isSwiping == true,
                    "prefix='\(prefix)' key='\(startKey)' factor=\(factor)x promoted to swipe mid-word"
                )
                plane.ended(id: id, sample: TypingLogTouchSample(point: pEnd, timestamp: t + 0.065))

                XCTAssertFalse(
                    field.text.contains(" "),
                    "prefix='\(prefix)' key='\(startKey)' factor=\(factor)x injected a space: '\(field.text)'"
                )
                XCTAssertEqual(
                    field.text, prefix + startKey,
                    "prefix='\(prefix)' key='\(startKey)' factor=\(factor)x corrupted text to '\(field.text)'"
                )
            }
        }

        // 2. Overlapping two-thumb rollover mid-word: thumb 1 holds while thumb 2 presses and drifts 1.55x pitch.
        for (prefix, startKey, dir) in rollCases {
            let (field, plane, _) = try makeSwipePlane(model: model, step: 0.05)
            try tapCentered(.character(String(prefix.first!)), on: plane, id: 1, at: 1.0)
            let heldKey = try XCTUnwrap(plane.engine.layout.key(.character(String(prefix.last!))))
            let heldPt = CGPoint(x: heldKey.frame.midX, y: heldKey.frame.midY)
            let secondKey = try XCTUnwrap(plane.engine.layout.key(.character(startKey)))
            let pitch = plane.engine.layout.swipePitch
            let s0 = CGPoint(x: secondKey.frame.midX, y: secondKey.frame.midY)
            let s1 = CGPoint(x: s0.x + dir * pitch * 1.55, y: s0.y)

            plane.began(id: 2, sample: TypingLogTouchSample(point: heldPt, timestamp: 1.05))
            plane.began(id: 3, sample: TypingLogTouchSample(point: s0, timestamp: 1.07))
            plane.ended(id: 2, sample: TypingLogTouchSample(point: heldPt, timestamp: 1.09))
            plane.moved(id: 3, sample: TypingLogTouchSample(point: s1, timestamp: 1.11))
            XCTAssertFalse(plane.swipe?.isSwiping == true, "two-thumb 1.55x rollover promoted to swipe")
            plane.ended(id: 3, sample: TypingLogTouchSample(point: s1, timestamp: 1.13))

            XCTAssertFalse(field.text.contains(" "), "two-thumb rollover injected space: '\(field.text)'")
            XCTAssertEqual(field.text, prefix + startKey, "two-thumb rollover mismatch for '\(prefix)+\(startKey)'")
        }
    }

    func testLowercaseCommonWordsResistStrongProperNounHijacksWhileIntentionalProperNounsWork() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let names = try XCTUnwrap(HexWordList.bundled("en", "names"))

        // Every proper noun below is strongly capitalised (en.names share >= 90) and rare
        // (unigramCost > SwipeTyping.commonNameCost = 10.0) in the bundled English model.
        let pairs: [(common: String, proper: String)] = [
            ("lots", "lakers"),
            ("time", "tina"),
            ("back", "beck"),
            ("part", "parker"),
            ("play", "plato"),
            ("work", "wong"),
            ("long", "logan"),
            ("home", "homer"),
        ]

        // 1. Lowercase mid-sentence swipe ranking prefers the common English word when within penalty margin;
        //    explicit shift restores the proper noun's unpenalised rank.
        let (rankField, rankPlane, _) = try makeSwipePlane(context: "we have", autocapitalization: .sentences, model: model)
        rankPlane.engine.refreshAutoCapitalization()
        XCTAssertFalse(rankPlane.engine.isUppercase)
        XCTAssertFalse(rankPlane.engine.swipeStartsSentence)
        let swipe = try XCTUnwrap(rankPlane.swipe)

        for (common, proper) in pairs {
            let share = try XCTUnwrap(names.value(of: proper), "missing '\(proper)' in en.names")
            XCTAssertGreaterThanOrEqual(share, TypingDecoder.strongProperNounShare, "'\(proper)' share \(share) < 90")
            let idx = try XCTUnwrap(model.index(of: proper), "missing '\(proper)' in en.hextm")
            XCTAssertGreaterThan(model.unigramCost(idx), SwipeTyping.commonNameCost, "'\(proper)' must be a rare model word")

            let close = [
                SwipeDecoder.Candidate(text: proper, cost: 10.0),
                SwipeDecoder.Candidate(text: common, cost: 11.5),
            ]
            XCTAssertEqual(
                swipe.ranked(close), [common, proper],
                "lowercase mid-sentence swipe should prefer '\(common)' over strong proper noun '\(proper)'"
            )
        }

        // Shift restores proper-noun priority across all 8 pairs.
        try tapCentered(.shift, on: rankPlane, id: 90, at: 5.0)
        XCTAssertTrue(rankPlane.engine.isUppercase)
        for (common, proper) in pairs {
            let close = [
                SwipeDecoder.Candidate(text: proper, cost: 10.0),
                SwipeDecoder.Candidate(text: common, cost: 11.5),
            ]
            XCTAssertEqual(
                swipe.ranked(close), [proper, common],
                "shifted swipe should restore unpenalised rank for '\(proper)'"
            )
        }
        _ = rankField

        // 2. End-to-end mid-sentence glides of all 8 common words stay lowercase common words
        //    and never hijack into a >= 90%-capitalised proper noun.
        for (common, _) in pairs {
            let (field, plane, _) = try makeSwipePlane(context: "we need", autocapitalization: .sentences, model: model)
            plane.engine.refreshAutoCapitalization()
            swipeWord(common, on: plane, id: 50, startTime: 2.0)
            let result = field.text.split(separator: " ").last.map(String.init) ?? ""
            XCTAssertEqual(result, result.lowercased(), "gliding '\(common)' unexpectedly capitalised to '\(result)'")
            let resultShare = names.value(of: result.lowercased()) ?? 0
            XCTAssertLessThan(resultShare, TypingDecoder.strongProperNounShare, "gliding '\(common)' hijacked to proper noun '\(result)'")
            if common == "lots" {
                XCTAssertTrue(["lots", "loss"].contains(result), "gliding 'lots' produced unexpected '\(result)'")
            } else {
                XCTAssertEqual(result, common, "gliding '\(common)' mid-sentence produced '\(result)'")
            }
        }

        // 3. Lowercase tap typos of all 8 common words resolve to the common word (or stay literal
        //    on harder dead-center cross-row slips) and never hijack into >= 90%-capitalised proper nouns.
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402)))
        let typoCases: [(context: String, typed: String, expectedCommon: String)] = [
            ("we have", "lpts", "lots"),
            ("right on", "tjme", "time"),
            ("go right", "bsck", "back"),
            ("the best", "psrt", "part"),
            ("let us", "plsy", "play"),
            ("hard at", "wkrk", "work"),
            ("all day", "lpng", "long"),
            ("go back", "hpme", "home"),
        ]
        for (context, typed, expectedCommon) in typoCases {
            let (target, engine, _) = try makeEngine(
                context: context + " ",
                autocapitalization: .sentences,
                model: model,
                step: 0.1
            )
            try tapCentered(typed + " ", on: engine)
            let committed = target.text.trimmingCharacters(in: .whitespaces).split(separator: " ").last.map(String.init) ?? ""
            let share = names.value(of: committed.lowercased()) ?? 0
            XCTAssertFalse(
                committed.first?.isUppercase == true && share >= TypingDecoder.strongProperNounShare,
                "lowercase typo '\(typed)' after '\(context)' hijacked into proper noun '\(committed)' (share \(share))"
            )
            XCTAssertEqual(committed, expectedCommon, "lowercase typo '\(typed)' expected '\(expectedCommon)', got '\(committed)'")
        }
        for (context, typed) in [("we have", "lkts"), ("all day", "lkng"), ("go back", "hkme")] {
            let (target, engine, _) = try makeEngine(
                context: context + " ",
                autocapitalization: .sentences,
                model: model,
                step: 0.1
            )
            try tapCentered(typed + " ", on: engine)
            let committed = target.text.trimmingCharacters(in: .whitespaces).split(separator: " ").last.map(String.init) ?? ""
            let share = names.value(of: committed.lowercased()) ?? 0
            XCTAssertFalse(
                committed.first?.isUppercase == true && share >= TypingDecoder.strongProperNounShare,
                "cross-row typo '\(typed)' hijacked into proper noun '\(committed)' (share \(share))"
            )
        }

        // 4. Ambiguous lowercase 'lakts' (nudged toward 'r') stays literal, while intentional proper nouns
        //    (exact 'lakers', capitalised 'Lakts', and unambiguous 'mray') still capitalise/correct.
        let l = try XCTUnwrap(keys.centres["l"])
        let a = try XCTUnwrap(keys.centres["a"])
        let k = try XCTUnwrap(keys.centres["k"])
        let t = try XCTUnwrap(keys.centres["t"])
        let r = try XCTUnwrap(keys.centres["r"])
        let s = try XCTUnwrap(keys.centres["s"])
        let nudgedLakts = [l, a, k, CGPoint(x: t.x + 0.30 * (r.x - t.x), y: t.y), s]

        let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
        ac.contextModel = model
        ac.decoder = TypingDecoder(model: model)
        ac.decoderKeys = keys
        ac.decoderBaselineKeys = keys
        ac.decoderTaps = nudgedLakts
        XCTAssertNil(
            ac.replacementOnSpace(beforeInput: "we have lakts", field: .text, autocorrectionType: .default),
            "lowercase 'lakts' must not hijack into 'Lakers'"
        )
        XCTAssertEqual(
            ac.replacementOnSpace(beforeInput: "we have Lakts", field: .text, autocorrectionType: .default)?.replacement,
            "Lakers",
            "capitalised 'Lakts' must still correct to 'Lakers'"
        )
        ac.decoderTaps = try "lakers".map { try XCTUnwrap(keys.centres[$0]) }
        XCTAssertEqual(
            ac.replacementOnSpace(beforeInput: "the lakers", field: .text, autocorrectionType: .default)?.replacement,
            "Lakers",
            "exact 'lakers' must still capitalise to 'Lakers'"
        )
        ac.decoderTaps = try "mray".map { try XCTUnwrap(keys.centres[$0]) }
        XCTAssertEqual(
            ac.replacementOnSpace(beforeInput: "ask mray", field: .text, autocorrectionType: .default)?.replacement,
            "Mary",
            "unambiguous proper-noun typo 'mray' must still correct to 'Mary'"
        )
    }

    // MARK: - Check 4: Conversational & multi-slip strip near-miss coverage

    func testConversationalAndMultiSlipNearMissesSurfaceInSuggestionStrip() async throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let cases: [(typed: String, expectedInStrip: String)] = [
            ("suxjss", "sucks"),
            ("tversikn", "version"),
            ("defjnjtely", "definitely"),
        ]

        for execution in [SuggestionWorker.Execution.immediate, .background] {
            for (typed, expectedInStrip) in cases {
                // 1. Near-miss appears in strip slots 1..2 and does not auto-replace on space.
                let (target, engine, _) = try makeEngine(execution: execution, model: model, step: 0.1)
                try tapCentered(typed, on: engine)
                if execution == .background {
                    await drainStrip(on: engine)
                }
                let match = engine.suggestions.dropFirst().first {
                    $0.replacement.lowercased() == expectedInStrip
                }
                XCTAssertNotNil(
                    match,
                    "[\(execution)] '\(typed)' should surface '\(expectedInStrip)' in strip tail: \(engine.suggestions.map(\.displayText))"
                )
                try tapCentered(" ", on: engine)
                XCTAssertEqual(
                    target.text, typed + " ",
                    "[\(execution)] strip-only near-miss '\(typed)' must stay literal on space"
                )

                // 2. Tapping the surfaced near-miss pill commits the intended word cleanly.
                let (tapTarget, tapEngine, _) = try makeEngine(execution: execution, model: model, step: 0.1)
                try tapCentered(typed, on: tapEngine)
                if execution == .background {
                    await drainStrip(on: tapEngine)
                }
                let pill = try XCTUnwrap(
                    tapEngine.suggestions.dropFirst().first { $0.replacement.lowercased() == expectedInStrip }
                )
                tapEngine.acceptSuggestion(pill)
                XCTAssertEqual(
                    tapTarget.text.lowercased(), expectedInStrip + " ",
                    "[\(execution)] tapping near-miss pill for '\(typed)' should commit '\(expectedInStrip) '"
                )
            }
        }
    }
}