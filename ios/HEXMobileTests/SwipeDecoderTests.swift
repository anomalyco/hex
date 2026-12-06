import CoreGraphics
import XCTest
@testable import HEX

/// Swipe typing's decoder (`SwipeDecoder`) on the bundled English, Spanish, French, German
/// and Polish models, with swipes drawn through Hex's own key geometry. It has its own file
/// because the decoder reads a path without the keys' engine and its fixtures are paths; how
/// the keys type a swipe is in FullKeyboardEngineTests.
@MainActor
final class SwipeDecoderTests: XCTestCase {
    private func decoder(_ language: KeyboardLanguage, swearing: Bool = false) throws -> (SwipeDecoder, TypingDecoder.Keys) {
        let model = try XCTUnwrap(TypingDecoderModel.bundled(language.rawValue), "the \(language) model is bundled")
        var decoder = SwipeDecoder(model: model)
        decoder.neverSuggest = TypingDecoder.NeverSuggest(
            OffensiveWords.bundled(language.rawValue).blocked(allowSwearing: swearing), model: model
        )
        if language == .english {
            decoder.extraWords = SwipeDecoder.ExtraWords(
                AutocorrectEngine.englishContractions, cost: { SwipeDecoder.costOfContraction($0) }, model: model
            )
        }
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 390, language: language)))
        return (decoder, keys)
    }

    private func read(_ word: String, _ decoder: SwipeDecoder, _ keys: TypingDecoder.Keys, after previous: String? = nil, offset: CGVector = .zero) -> [String] {
        decoder.decode(SwipePath.through(word, keys: keys, offset: offset), keys: keys, previous: previous).map(\.text)
    }

    func testCleanSwipesReadAsTheirWords() throws {
        let (en, keys) = try decoder(.english)
        for word in ["hello", "the", "keyboard", "world", "typing", "people", "because", "quick", "with", "you", "and"] {
            XCTAssertEqual(read(word, en, keys).first, word)
        }
    }

    /// A finger that runs low all the way (as taps land below the keys' centres), or low and
    /// to the left.
    func testASwipeOffTheCentresStillReads() throws {
        let (en, keys) = try decoder(.english)
        for off in [CGVector(dx: 0, dy: keys.pitch.height * 0.3), CGVector(dx: -keys.pitch.width / 4, dy: keys.pitch.height / 4)] {
            for word in ["hello", "keyboard", "people", "world", "typing", "because", "quick"] {
                XCTAssertEqual(read(word, en, keys, offset: off).first, word, "\(off)")
            }
        }
    }

    func testSpanishSwipesKeepTheirAccentsAndTheirÑ() throws {
        let (es, keys) = try decoder(.spanish)
        for word in ["año", "también", "gracias", "mañana", "niño", "teclado"] {
            XCTAssertEqual(read(word, es, keys).first, word)
        }
        XCTAssertEqual(Set(read("esta", es, keys).prefix(2)), ["esta", "está"], "one path, both readings")
    }

    /// Settings › Labs › Swipe typing in more languages reads French (France), German
    /// and Polish on their own layouts too: an accented letter is read on its base letter's
    /// key, and French's AZERTY and German's QWERTZ are the keys as drawn.
    func testFrenchGermanAndPolishSwipesReadTheirWords() throws {
        for (language, word) in [(KeyboardLanguage.french, "bonjour"), (.german, "hallo"), (.polish, "dzień")] {
            let (decoder, keys) = try decoder(language)
            XCTAssertTrue(read(word, decoder, keys).prefix(2).contains(word), "\(language): \(word)")
        }
    }

    /// Google Books splits "don't" into "do n't", so the model barely counts it: the decoder
    /// reads Hex's English contractions as common words.
    func testContractionsReadAsCommonWords() throws {
        let (en, keys) = try decoder(.english)
        XCTAssertEqual(read("dont", en, keys).first, "don't")
        XCTAssertEqual(read("im", en, keys).first, "I'm")
    }

    func testTheWordBeforePicksBetweenWordsOnOnePath() throws {
        let (en, keys) = try decoder(.english)
        XCTAssertEqual(Array(read("to", en, keys).prefix(2)), ["to", "too"])
        XCTAssertEqual(read("too", en, keys, after: "far").first, "too")
    }

    func testSlursAreNeverReadAndSwearWordsOnlyWhenAsked() throws {
        for language in [KeyboardLanguage.english, .spanish] {
            let words = OffensiveWords.bundled(language.rawValue)
            for swearing in [false, true] {
                let (decoder, keys) = try decoder(language, swearing: swearing)
                let probes = language == .english ? ["fuck", "shit", "bitch", "nigger", "faggot"] : ["mierda", "cabron", "maricón"]
                for probe in probes {
                    for reading in read(probe, decoder, keys) {
                        XCTAssertFalse(words.blocks(reading, allowSwearing: swearing), "\(probe) read as \(reading), swear words \(swearing)")
                    }
                }
            }
        }
        let (swearing, keys) = try decoder(.english, swearing: true)
        XCTAssertEqual(read("fuck", swearing, keys).first, "fuck", "with Suggest swear words on")
    }

    /// A straight stroke runs over the letters between its ends: "tired" and "tied" draw one
    /// line from i to e, "wire" and "write" one from w to i and back to e. Only where the
    /// finger slowed tells them apart (X tester: guesses didn't account for the letters under
    /// the swipe), so a pause on a letter the stroke crosses reads it, and the same stroke
    /// without one doesn't.
    func testAPauseOnALetterTheStrokeCrossesReadsIt() throws {
        let (en, keys) = try decoder(.english)
        func read(_ word: String, pausingOn pauses: Set<Int>) -> String? {
            let (points, times) = SwipePath.timed(word, keys: keys, pausingOn: pauses)
            return en.decode(points, times: times, keys: keys).first?.text
        }
        // The pauses are on the letters' keys in order (t i r e d: r is 2).
        XCTAssertEqual(read("tired", pausingOn: [2]), "tired")
        XCTAssertEqual(read("tired", pausingOn: []), "tied", "the same path, no pause on r")
        XCTAssertEqual(read("tire", pausingOn: [2]), "tire")
        XCTAssertEqual(read("tie", pausingOn: []), "tie")
        XCTAssertEqual(read("wire", pausingOn: [2]), "wire")
        XCTAssertEqual(read("write", pausingOn: [1, 3]), "write")
        XCTAssertEqual(read("greet", pausingOn: [1]), "greet")
        XCTAssertEqual(read("get", pausingOn: []), "get")
    }

    /// A pause off the word's keys counts against it: p to t along the top row is "put" when
    /// the finger slows on u and "pit" on i; slowing on o and u offers the much rarer "pout".
    func testAPauseOffTheWordsKeysCountsAgainstIt() throws {
        let (en, keys) = try decoder(.english)
        func read(_ word: String, pausingOn pauses: Set<Int>) -> [String] {
            let (points, times) = SwipePath.timed(word, keys: keys, pausingOn: pauses)
            return en.decode(points, times: times, keys: keys).map(\.text)
        }
        XCTAssertEqual(read("put", pausingOn: [1]).first, "put")
        XCTAssertEqual(read("pit", pausingOn: [1]).first, "pit")
        XCTAssertTrue(read("pout", pausingOn: [1, 2]).prefix(3).contains("pout"))
        XCTAssertFalse(read("put", pausingOn: [1]).prefix(3).contains("pout"), "no pause on o, no pout")
        // Touches that all arrive at once (a test's, or no clock) read as before.
        let (points, _) = SwipePath.timed("pout", keys: keys, pausingOn: [1, 2])
        let still = [TimeInterval](repeating: 0, count: points.count)
        XCTAssertEqual(en.decode(points, times: still, keys: keys).map(\.text), en.decode(points, keys: keys).map(\.text))
    }

    func testAPathTooShortReadsAsNothing() throws {
        let (en, keys) = try decoder(.english)
        let h = try XCTUnwrap(keys.centres["h"])
        XCTAssertTrue(en.decode([h, CGPoint(x: h.x + 4, y: h.y)], keys: keys).isEmpty)
        XCTAssertTrue(en.decode([h], keys: keys).isEmpty)
    }

    func testDoubleLetterMicroLoopsAndKeyHoldsDisambiguateSharedPaths() throws {
        let (en, keys) = try decoder(.english)
        let loopRadius = keys.pitch.width * 0.28

        func looped(_ word: String, repeating index: Int) -> [CGPoint] {
            var centres: [CGPoint] = []
            for ch in word {
                if let c = keys.centres[ch], centres.last != c { centres.append(c) }
            }
            var pts = [centres[0]]
            for (segIdx, (a, b)) in zip(centres, centres.dropFirst()).enumerated() {
                let steps = max(1, Int((hypot(b.x - a.x, b.y - a.y) / 6).rounded(.up)))
                for s in 1...steps {
                    let t = CGFloat(s) / CGFloat(steps)
                    pts.append(CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
                }
                if segIdx + 1 == index {
                    for s in 1...14 {
                        let theta = (2 * .pi * CGFloat(s)) / 14
                        pts.append(CGPoint(x: b.x + loopRadius * (cos(theta) - 1), y: b.y + loopRadius * sin(theta)))
                    }
                }
            }
            return pts
        }

        // Micro-loops select the doubled-letter reading without disturbing plain straight swipes.
        XCTAssertEqual(en.decode(looped("to", repeating: 1), keys: keys).first?.text, "too")
        XCTAssertEqual(en.decode(looped("of", repeating: 1), keys: keys).first?.text, "off")
        XCTAssertEqual(en.decode(looped("pol", repeating: 2), keys: keys).first?.text, "poll")
        XCTAssertEqual(en.decode(looped("pol", repeating: 1), keys: keys).first?.text, "pool")
        XCTAssertEqual(en.decode(looped("red", repeating: 1), keys: keys).first?.text, "reed")
        XCTAssertEqual(en.decode(looped("fed", repeating: 1), keys: keys).first?.text, "feed")
        XCTAssertEqual(en.decode(looped("hel", repeating: 1), keys: keys).first?.text, "heel")
        XCTAssertEqual(en.decode(looped("tre", repeating: 2), keys: keys).first?.text, "tree")

        // Stationary final-key hold before lift selects "too" and "off".
        let (toPts, toTimes) = SwipePath.timed("to", keys: keys, pausingOn: [])
        var heldPts = toPts
        var heldTimes = toTimes
        heldPts.append(toPts[toPts.count - 1])
        heldTimes.append(toTimes[toTimes.count - 1] + 0.14)
        XCTAssertEqual(en.decode(heldPts, times: heldTimes, keys: keys).first?.text, "too")
        XCTAssertEqual(en.decode(toPts, times: toTimes, keys: keys).first?.text, "to")
    }

    func testElevenColumnSwipePitchMatchesDrawnCharacterKeys() {
        let german = KeyboardLayout(width: 402, language: .german)
        XCTAssertEqual(german.swipePitch, german.characterWidth + german.metrics.gap, accuracy: 0.01)
        XCTAssertLessThan(german.swipePitch, german.letterWidth + german.metrics.gap - 2.0)
    }

    func testCoalescedSubFrameSamplesReachSwipeTypingStroke() throws {
        let target = FixtureTextTarget()
        let defaults = UserDefaults(suiteName: "SwipeCoalesced-\(UUID().uuidString)")!
        let engine = FullKeyboardEngine(
            suggestionExecution: .immediate,
            target: target,
            autocorrect: AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults))
        )
        engine.width = 390
        engine.configureForField()
        let swipe = SwipeTyping(engine: engine, model: try XCTUnwrap(TypingDecoderModel.bundled("en")))
        let pts = SwipePath.through("tired", keys: engine.swipeKeys)
        engine.touchBegan(id: 1, at: pts[0])
        swipe.began(id: 1, at: pts[0], time: 10.0)
        // Feed intermediate points as 240 Hz coalesced samples with a dwell on 'r', and only the end point as frame move.
        let rCentre = try XCTUnwrap(engine.swipeKeys.centres["r"])
        var t = 10.0
        for p in pts.dropFirst().dropLast() {
            let nearR = hypot(p.x - rCentre.x, p.y - rCentre.y) < 4
            t += nearR ? 0.16 : 0.008
            swipe.recordCoalesced(id: 1, point: p, time: t)
        }
        t += 0.008
        _ = swipe.moved(id: 1, to: pts[pts.count - 1], time: t)
        swipe.ended(id: 1, at: pts[pts.count - 1], time: t + 0.008)
        XCTAssertEqual(target.text.lowercased(), "tired")
    }

    func testPlainSwipesCornersAnd1DJitterNeverFalsePositiveDoubleLetters() throws {
        let (en, keys) = try decoder(.english)

        // Plain fast swipes without loops or stationary holds keep their non-doubled readings.
        for word in ["to", "of", "red", "fed", "get", "son"] {
            let (pts, times) = SwipePath.timed(word, keys: keys, pausingOn: [])
            XCTAssertEqual(en.decode(pts, times: times, keys: keys).first?.text, word, "plain " + word)
        }

        // Sharp geometric corners (>= 30 degrees) without stationary holds never trigger repeat dwells.
        for word in ["fled", "held", "for", "dog", "bad"] {
            let (pts, times) = SwipePath.timed(word, keys: keys, pausingOn: [])
            XCTAssertEqual(en.decode(pts, times: times, keys: keys).first?.text, word, "corner " + word)
        }

        // 1D horizontal back-and-forth jitter on a key (zero vertical breadth) never counts as a 2D loop.
        var jitterTo = SwipePath.through("to", keys: keys)
        let o = try XCTUnwrap(keys.centres["o"])
        for dx in [CGFloat(9), CGFloat(-9), CGFloat(8), CGFloat(-8), CGFloat(0)] {
            jitterTo.append(CGPoint(x: o.x + dx, y: o.y))
        }
        XCTAssertEqual(en.decode(jitterTo, keys: keys).first?.text, "to")
    }

    func testCoalescedTouchesDropOutOfOrderStaleSamplesAndBoundStationaryHoldMemory() throws {
        var stroke = SwipeTyping.Stroke()
        stroke.add(CGPoint(x: 40, y: 80), at: 10.0)
        XCTAssertFalse(stroke.acceptsCoalesced(CGPoint(x: 42, y: 80), at: 9.98))
        XCTAssertFalse(stroke.acceptsCoalesced(CGPoint(x: 40, y: 80), at: 10.0))
        for s in 1...240 {
            let p = CGPoint(x: 40 + CGFloat(s % 2) * 0.01, y: 80)
            let t = 10.0 + Double(s) / 240.0
            XCTAssertTrue(stroke.acceptsCoalesced(p, at: t))
            stroke.add(p, at: t)
        }
        XCTAssertEqual(stroke.points.count, 2, "stationary 240 Hz flood must coalesce in place")
        XCTAssertEqual(stroke.times.last ?? 0, 11.0, accuracy: 1e-6)

        let suite = "SwipeHold240-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let target = FixtureTextTarget()
        let engine = FullKeyboardEngine(
            suggestionExecution: .immediate,
            target: target,
            autocorrect: AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults))
        )
        engine.width = 402
        engine.configureForField()
        let swipe = SwipeTyping(engine: engine, model: try XCTUnwrap(TypingDecoderModel.bundled("en")))
        let pts = SwipePath.through("of", keys: engine.swipeKeys)
        engine.touchBegan(id: 1, at: pts[0])
        swipe.began(id: 1, at: pts[0], time: 20.0)
        var t = 20.0
        for p in pts.dropFirst() {
            t += 0.008
            _ = swipe.moved(id: 1, to: p, time: t)
        }
        let endPt = pts[pts.count - 1]
        for _ in 0..<40 {
            t += 1.0 / 240.0
            swipe.recordCoalesced(id: 1, point: endPt, time: t)
        }
        swipe.ended(id: 1, at: endPt, time: t + 1.0 / 240.0)
        XCTAssertEqual(target.text.lowercased(), "off")
    }

    func testLargeVocabularySkipBitsetBoundsAndLayoutRotationUpdates() throws {
        let plModel = try XCTUnwrap(TypingDecoderModel.bundled("pl"))
        XCTAssertGreaterThanOrEqual(plModel.wordCount, 100_000)
        var plDecoder = SwipeDecoder(model: plModel)
        var blocked = TypingDecoder.NeverSuggest()
        blocked.words = [0, plModel.wordCount - 1]
        if let dzienIdx = plModel.index(of: "dzień") {
            blocked.words.insert(dzienIdx)
        }
        plDecoder.neverSuggest = blocked
        plDecoder.extraWords = SwipeDecoder.ExtraWords(["custompolishword"], cost: 9.0, model: plModel)
        let plLayout = KeyboardLayout(width: 402, language: .polish)
        let plKeys = try XCTUnwrap(TypingDecoder.Keys(layout: plLayout))
        let plCandidates = plDecoder.decode(SwipePath.through("dzień", keys: plKeys), keys: plKeys).map(\.text)
        XCTAssertFalse(plCandidates.contains("dzień"), "skip bitset must filter blocked word on 150k-word model")

        let target = FixtureTextTarget()
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: AutocorrectEngine())
        engine.width = 402
        engine.orientation = .portrait
        engine.language = .english
        engine.configureForField()
        let portraitPitch = engine.swipeKeys.pitch.width

        engine.orientation = .landscape
        engine.width = 874
        let landscapePitch = engine.swipeKeys.pitch.width
        XCTAssertGreaterThan(landscapePitch, portraitPitch + 15)

        engine.orientation = .portrait
        engine.width = 402
        engine.language = .german
        XCTAssertEqual(engine.swipeKeys.pitch.width, engine.layout.swipePitch, accuracy: 0.01)
        XCTAssertLessThan(engine.swipeKeys.pitch.width, portraitPitch - 2.0)

        engine.language = .english
        engine.letterLayout = .dvorak
        XCTAssertEqual(engine.swipeKeys.pitch.width, engine.layout.swipePitch, accuracy: 0.01)
    }
}

/// Swipes for tests: straight strokes through the centres of a word's keys.
enum SwipePath {
    /// Through the centres of `word`'s keys on `keys` (an accented letter on its base
    /// letter's key, an apostrophe on none), a point every `step` points, moved by `offset`.
    static func through(_ word: String, keys: TypingDecoder.Keys, offset: CGVector = .zero, step: CGFloat = 6) -> [CGPoint] {
        var centres: [CGPoint] = []
        for letter in word.lowercased() where letter != "'" {
            let base = String(letter).decomposedStringWithCanonicalMapping.unicodeScalars.first.map(Character.init)
            guard let centre = keys.centres[letter] ?? base.flatMap({ keys.centres[$0] }) else { continue }
            if centres.last != centre { centres.append(centre) }
        }
        guard let first = centres.first else { return [] }
        var points = [first]
        for (a, b) in zip(centres, centres.dropFirst()) {
            let count = max(1, Int((hypot(b.x - a.x, b.y - a.y) / step).rounded(.up)))
            for i in 1...count {
                let t = CGFloat(i) / CGFloat(count)
                points.append(CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
            }
        }
        return points.map { CGPoint(x: $0.x + offset.dx, y: $0.y + offset.dy) }
    }

    /// Through `word`'s keys as `through` does, at an even 750 points a second, with the
    /// touches' times: the finger stays `pause` seconds on the keys at `pausingOn` (indexes
    /// into the word's keys, repeats run together), sending nothing meanwhile, as a still
    /// finger does.
    static func timed(_ word: String, keys: TypingDecoder.Keys, pausingOn pauses: Set<Int>, pause: TimeInterval = 0.15) -> (points: [CGPoint], times: [TimeInterval]) {
        var centres: [CGPoint] = []
        for letter in word.lowercased() where letter != "'" {
            let base = String(letter).decomposedStringWithCanonicalMapping.unicodeScalars.first.map(Character.init)
            guard let centre = keys.centres[letter] ?? base.flatMap({ keys.centres[$0] }) else { continue }
            if centres.last != centre { centres.append(centre) }
        }
        guard let first = centres.first else { return ([], []) }
        var points = [first]
        var times: [TimeInterval] = [0]
        let step: CGFloat = 6, perStep: TimeInterval = 0.008
        for (index, (a, b)) in zip(centres, centres.dropFirst()).enumerated() {
            let count = max(1, Int((hypot(b.x - a.x, b.y - a.y) / step).rounded(.up)))
            for i in 1...count {
                let t = CGFloat(i) / CGFloat(count)
                points.append(CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
                // The first point after a paused key comes only once the finger moves on.
                times.append(times[times.count - 1] + perStep + (i == 1 && pauses.contains(index) ? pause : 0))
            }
        }
        return (points, times)
    }
}
