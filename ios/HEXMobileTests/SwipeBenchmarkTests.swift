import QuartzCore
import UIKit
import XCTest
@testable import HEX

/// Deterministic accuracy and latency benchmark for HEXKeyboard swipe typing
/// (`SwipeDecoder` + `SwipeTyping` + `KeyboardKeyPlaneView`).
@MainActor
final class SwipeBenchmarkTests: XCTestCase {
    private var savedMajorVersion = 0

    override func setUp() async throws {
        savedMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = savedMajorVersion
    }

    private static func percentile(_ sorted: [Double], _ p: Double) -> Double {
        guard !sorted.isEmpty else { return 0 }
        let idx = min(sorted.count - 1, max(0, Int((Double(sorted.count - 1) * p).rounded())))
        return sorted[idx]
    }

    private func makeDecoder(_ language: KeyboardLanguage = .english) throws -> (SwipeDecoder, TypingDecoder.Keys, KeyboardLayout) {
        let model = try XCTUnwrap(TypingDecoderModel.bundled(language.rawValue))
        var decoder = SwipeDecoder(model: model)
        decoder.neverSuggest = TypingDecoder.NeverSuggest(
            OffensiveWords.bundled(language.rawValue).blocked(allowSwearing: false), model: model
        )
        if language == .english {
            decoder.extraWords = SwipeDecoder.ExtraWords(
                AutocorrectEngine.englishContractions,
                cost: { SwipeDecoder.costOfContraction($0) },
                model: model
            )
        }
        let layout = KeyboardLayout(width: 402, language: language)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
        return (decoder, keys, layout)
    }

    /// Generates a swipe path for `word`, optionally drawing a small circular micro-loop of
    /// `loopRadius` points on any repeated letter key, or holding `dwell` seconds on any
    /// repeated letter key (including stationary hold before lift on a doubled final letter).
    private static func gestureForWord(
        _ word: String,
        keys: TypingDecoder.Keys,
        offset: CGVector = .zero,
        loopRadius: CGFloat = 0,
        repeatDwell: TimeInterval = 0
    ) -> (points: [CGPoint], times: [TimeInterval]) {
        var vertices: [(centre: CGPoint, repeated: Bool)] = []
        var prevChar: Character?
        for ch in word.lowercased() where ch != "'" {
            let base = String(ch).decomposedStringWithCanonicalMapping.unicodeScalars.first.map(Character.init)
            guard let c = keys.centres[ch] ?? base.flatMap({ keys.centres[$0] }) else { continue }
            if ch == prevChar, !vertices.isEmpty {
                vertices[vertices.count - 1].repeated = true
            } else if vertices.last?.centre == c {
                vertices[vertices.count - 1].repeated = true
            } else {
                vertices.append((c, false))
            }
            prevChar = ch
        }
        guard let first = vertices.first else { return ([], []) }
        let step: CGFloat = 6.0
        let perStep: TimeInterval = 0.008
        var points: [CGPoint] = [CGPoint(x: first.centre.x + offset.dx, y: first.centre.y + offset.dy)]
        var times: [TimeInterval] = [0]

        func appendLoop(around centre: CGPoint, radius: CGFloat) {
            let loopSteps = 14
            for s in 1...loopSteps {
                let angle = (2.0 * .pi * CGFloat(s)) / CGFloat(loopSteps)
                let lx = centre.x + offset.dx + radius * (cos(angle) - 1.0)
                let ly = centre.y + offset.dy + radius * sin(angle)
                points.append(CGPoint(x: lx, y: ly))
                times.append(times[times.count - 1] + 0.006)
            }
        }

        if first.repeated {
            if loopRadius > 0 { appendLoop(around: first.centre, radius: loopRadius) }
        }

        for idx in 1..<vertices.count {
            let a = vertices[idx - 1].centre
            let b = vertices[idx].centre
            let segCount = max(1, Int((hypot(b.x - a.x, b.y - a.y) / step).rounded(.up)))
            for s in 1...segCount {
                let t = CGFloat(s) / CGFloat(segCount)
                let p = CGPoint(x: a.x + (b.x - a.x) * t + offset.dx, y: a.y + (b.y - a.y) * t + offset.dy)
                let pauseBeforeMove = (s == 1 && idx - 1 > 0 && vertices[idx - 1].repeated && repeatDwell > 0) ? repeatDwell : 0
                let pauseAfterStart = (s == 1 && idx == 1 && first.repeated && repeatDwell > 0) ? repeatDwell : 0
                points.append(p)
                times.append(times[times.count - 1] + perStep + pauseBeforeMove + pauseAfterStart)
            }
            if vertices[idx].repeated {
                if loopRadius > 0 {
                    appendLoop(around: b, radius: loopRadius)
                } else if idx == vertices.count - 1, repeatDwell > 0 {
                    // Finger reaches the final key, holds still on it for `repeatDwell`, then lifts.
                    points.append(CGPoint(x: b.x + offset.dx, y: b.y + offset.dy))
                    times.append(times[times.count - 1] + repeatDwell)
                }
            }
        }
        return (points, times)
    }

    func testSwipeAccuracyDoubleLetterAndLatencyBenchmark() throws {
        let (en, keys, _) = try makeDecoder(.english)

        var total = 0
        var top1 = 0
        var top3 = 0
        var doubleTotal = 0
        var doubleTop1 = 0
        var returnTotal = 0
        var returnTop1 = 0
        var latenciesMs: [Double] = []
        latenciesMs.reserveCapacity(600)
        var misses: [String] = []

        func record(_ candidates: [String], expected: String, category: String? = nil) {
            let exp = expected.lowercased()
            let lower = candidates.map { $0.lowercased() }
            total += 1
            if category == "double" { doubleTotal += 1 }
            if category == "return" { returnTotal += 1 }
            if lower.first == exp {
                top1 += 1
                top3 += 1
                if category == "double" { doubleTop1 += 1 }
                if category == "return" { returnTop1 += 1 }
            } else {
                if lower.prefix(3).contains(exp) { top3 += 1 }
                if misses.count < 24 {
                    misses.append("\(expected)->\(candidates.first ?? "nil")")
                }
            }
        }

        // 1. 240 everyday swipes across 4 finger profiles (60 words x 4 offsets).
        let everyday: [(prev: String?, word: String)] = [
            (nil, "hello"), ("hello", "world"), ("the", "keyboard"), ("is", "working"), ("very", "quick"),
            ("many", "people"), ("just", "because"), ("good", "morning"), ("see", "tomorrow"), ("right", "now"),
            ("under", "control"), ("every", "single"), ("something", "different"), ("first", "place"), ("long", "time"),
            ("another", "question"), ("without", "problem"), ("before", "dinner"), ("after", "lunch"), ("fresh", "water"),
            ("quiet", "street"), ("early", "flight"), ("clean", "design"), ("simple", "answer"), ("better", "choice"),
            ("around", "seven"), ("during", "winter"), ("inside", "pocket"), ("across", "bridge"), ("behind", "window"),
            ("strong", "signal"), ("modern", "system"), ("memory", "budget"), ("native", "device"), ("smooth", "motion"),
            ("public", "branch"), ("direct", "change"), ("normal", "number"), ("second", "chance"), ("common", "ground"),
            ("almost", "ready"), ("always", "helpful"), ("already", "started"), ("several", "friends"), ("nothing", "wrong"),
            ("through", "forest"), ("between", "lines"), ("against", "nature"), ("towards", "center"), ("whether", "possible"),
            ("general", "history"), ("special", "project"), ("private", "message"), ("current", "version"), ("default", "setting"),
            ("minutes", "later"), ("hundred", "percent"), ("weather", "report"), ("evening", "train"), ("weekend", "plans"),
        ]
        let offsets: [CGVector] = [
            .zero,
            CGVector(dx: 0, dy: keys.pitch.height * 0.22),
            CGVector(dx: -keys.pitch.width * 0.18, dy: keys.pitch.height * 0.18),
            CGVector(dx: keys.pitch.width * 0.16, dy: -keys.pitch.height * 0.14),
        ]
        for off in offsets {
            for item in everyday {
                let (pts, times) = Self.gestureForWord(item.word, keys: keys, offset: off)
                let t0 = CACurrentMediaTime()
                let out = en.decode(pts, times: times, keys: keys, previous: item.prev, limit: 4).map(\.text)
                latenciesMs.append((CACurrentMediaTime() - t0) * 1_000)
                record(out, expected: item.word)
            }
        }

        // 2. 80 straight-line collinear pause vs non-pause swipes (20 cases x 4 passes).
        let collinear: [(pathWord: String, pauses: Set<Int>, expected: String)] = [
            ("tired", [2], "tired"), ("tired", [], "tied"),
            ("tire", [2], "tire"), ("tie", [], "tie"),
            ("wire", [2], "wire"), ("write", [1, 3], "write"),
            ("greet", [1], "greet"), ("get", [], "get"),
            ("put", [1], "put"), ("pit", [1], "pit"),
            ("quiet", [2], "quiet"), ("quit", [], "quit"),
            ("quite", [3], "quite"), ("wait", [1], "wait"),
            ("wit", [], "wit"), ("paint", [1], "paint"),
            ("pant", [], "pant"), ("dairy", [1], "dairy"),
            ("day", [], "day"), ("trail", [1], "trail"),
        ]
        for _ in 0..<4 {
            for item in collinear {
                let (pts, times) = SwipePath.timed(item.pathWord, keys: keys, pausingOn: item.pauses)
                let t0 = CACurrentMediaTime()
                let out = en.decode(pts, times: times, keys: keys, limit: 4).map(\.text)
                latenciesMs.append((CACurrentMediaTime() - t0) * 1_000)
                record(out, expected: item.expected)
            }
        }

        // 3. 120 double-letter swipes: 60 with micro-loops + 60 with key-holds (including end-key holds).
        let doubleWords = [
            "too", "off", "poll", "pool", "reed", "feed", "heel", "bell", "add", "loop",
            "deer", "see", "well", "been", "good", "tree", "free", "book", "feel", "need",
        ]
        for radiusScale in [CGFloat(0.24), CGFloat(0.30), CGFloat(0.35)] {
            let r = keys.pitch.width * radiusScale
            for word in doubleWords {
                let (pts, times) = Self.gestureForWord(word, keys: keys, loopRadius: r)
                let t0 = CACurrentMediaTime()
                let out = en.decode(pts, times: times, keys: keys, limit: 4).map(\.text)
                latenciesMs.append((CACurrentMediaTime() - t0) * 1_000)
                record(out, expected: word, category: "double")
            }
        }
        for dwell in [0.11, 0.14, 0.18] {
            for word in doubleWords {
                let (pts, times) = Self.gestureForWord(word, keys: keys, repeatDwell: dwell)
                let t0 = CACurrentMediaTime()
                let out = en.decode(pts, times: times, keys: keys, limit: 4).map(\.text)
                latenciesMs.append((CACurrentMediaTime() - t0) * 1_000)
                record(out, expected: word, category: "double")
            }
        }

        // 4. 60 contractions & multilingual swipes (English contractions, Spanish, French, German 11-col, Polish).
        let contractions: [(raw: String, expected: String)] = [
            ("dont", "don't"), ("im", "i'm"), ("cant", "can't"), ("wont", "won't"), ("its", "it's"), ("youre", "you're"),
        ]
        let (es, esKeys, _) = try makeDecoder(.spanish)
        let (fr, frKeys, _) = try makeDecoder(.french)
        let (de, deKeys, _) = try makeDecoder(.german)
        let (pl, plKeys, _) = try makeDecoder(.polish)
        for _ in 0..<4 {
            for c in contractions {
                let pts = SwipePath.through(c.raw, keys: keys)
                let t0 = CACurrentMediaTime()
                let out = en.decode(pts, keys: keys, limit: 4).map(\.text)
                latenciesMs.append((CACurrentMediaTime() - t0) * 1_000)
                record(out, expected: c.expected)
            }
            for w in ["año", "también", "mañana", "gracias"] {
                let pts = SwipePath.through(w, keys: esKeys)
                let out = es.decode(pts, keys: esKeys, limit: 4).map(\.text)
                record(out, expected: w)
            }
            for (dec, k, w) in [(fr, frKeys, "bonjour"), (de, deKeys, "hallo"), (de, deKeys, "morgen"), (de, deKeys, "wasser"), (pl, plKeys, "dzień")] {
                let pts = SwipePath.through(w, keys: k)
                let out = dec.decode(pts, keys: k, limit: 4).map(\.text)
                record(out, expected: w)
            }
        }

        // 5. 60 end-to-end return-to-start words & accidental slid-tap guards through KeyboardKeyPlaneView.
        let suiteName = "SwipeBench-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let target = FixtureTextTarget()
        target.autocapitalizationType = .sentences
        let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
        engine.width = 402
        engine.configureForField()
        let plane = KeyboardKeyPlaneView(engine: engine)
        plane.swipe = SwipeTyping(engine: engine, model: try XCTUnwrap(TypingDecoderModel.bundled("en")))

        let returnWords = ["dad", "mom", "eye", "lol", "radar", "did", "nun", "pep", "wow", "tot"]
        for _ in 0..<5 {
            for word in returnWords {
                while target.hasText { target.deleteBackward() }
                engine.textDidChange()
                target.insertText("the ")
                engine.textDidChange()
                let pts = SwipePath.through(word, keys: engine.swipeKeys)
                plane.began(id: 1, sample: TypingLogTouchSample(point: pts[0], timestamp: 10))
                for (idx, p) in pts.dropFirst().enumerated() {
                    plane.moved(id: 1, sample: TypingLogTouchSample(point: p, timestamp: 10 + Double(idx + 1) * 0.008))
                }
                plane.ended(id: 1, sample: TypingLogTouchSample(point: pts[pts.count - 1], timestamp: 10 + Double(pts.count) * 0.008))
                let got = String(target.text.dropFirst(4))
                record([got], expected: word, category: "return")
            }
        }
        // Plus 10 accidental out-and-back single-letter slid taps ("this is a").
        for _ in 0..<10 {
            while target.hasText { target.deleteBackward() }
            engine.textDidChange()
            for w in ["this", "is"] {
                let pts = SwipePath.through(w, keys: engine.swipeKeys)
                plane.began(id: 1, sample: TypingLogTouchSample(point: pts[0], timestamp: 20))
                for p in pts.dropFirst() { plane.moved(id: 1, sample: TypingLogTouchSample(point: p, timestamp: 20.05)) }
                plane.ended(id: 1, sample: TypingLogTouchSample(point: pts[pts.count - 1], timestamp: 20.1))
            }
            let aKey = try XCTUnwrap(engine.layout.key(.character("a")))
            let aCenter = CGPoint(x: aKey.frame.midX, y: aKey.frame.midY)
            let far = engine.layout.swipePitch * 1.3
            let outPts = stride(from: 0, through: far, by: 3).map { CGPoint(x: aCenter.x + $0, y: aCenter.y) }
            let slidePts = outPts + outPts.reversed().dropFirst()
            plane.began(id: 2, sample: TypingLogTouchSample(point: slidePts[0], timestamp: 21))
            for p in slidePts.dropFirst() { plane.moved(id: 2, sample: TypingLogTouchSample(point: p, timestamp: 21.05)) }
            plane.ended(id: 2, sample: TypingLogTouchSample(point: slidePts[slidePts.count - 1], timestamp: 21.1))
            let got = target.text
            record([got == "This is a" ? "a" : got], expected: "a", category: "return")
        }

        latenciesMs.sort()
        let top1Pct = Double(top1) * 100.0 / Double(max(1, total))
        let top3Pct = Double(top3) * 100.0 / Double(max(1, total))
        let doublePct = Double(doubleTop1) * 100.0 / Double(max(1, doubleTotal))
        let p50Ms = Self.percentile(latenciesMs, 0.50)
        let p95Ms = Self.percentile(latenciesMs, 0.95)

        print(String(
            format: "HEX-PR2-SWIPE total=%d top1=%d (%.2f%%) top3=%d (%.2f%%) double=%d/%d (%.2f%%) return=%d/%d p50_ms=%.3f p95_ms=%.3f misses=%@",
            total, top1, top1Pct, top3, top3Pct, doubleTop1, doubleTotal, doublePct,
            returnTop1, returnTotal, p50Ms, p95Ms, misses.joined(separator: ",")
        ))

        XCTAssertEqual(total, 560)
        XCTAssertGreaterThanOrEqual(top1, 540, "overall swipe Top-1 accuracy must exceed 96%")
        XCTAssertEqual(top3, 560, "overall swipe Top-3 accuracy must reach 100%")
        XCTAssertGreaterThanOrEqual(doubleTop1, 118, "double-letter loop and dwell swipes must exceed 98%")
        XCTAssertEqual(returnTop1, 60)
    }
}
