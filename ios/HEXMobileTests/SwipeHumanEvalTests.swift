import QuartzCore
import UIKit
import XCTest
@testable import HEX

/// Real-human swipe evaluation harness (MIT futo-org/swipe.futo.org via HEX_FUTO_SWIPE_PATH)
/// plus deterministic human-kinematics regression tests that run in every unit-test pass.
@MainActor
final class SwipeHumanEvalTests: XCTestCase {
    private var savedMajorVersion = 0

    override func setUp() async throws {
        savedMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = savedMajorVersion
    }

    private struct CorpusFile: Decodable {
        var split: String
        var count: Int
        var swipes: [CorpusSwipe]
    }

    private struct CorpusSwipe: Decodable {
        var id: Int
        var word: String
        var previous: String?
        var startsSentence: Bool
        var x: [Double]
        var y: [Double]
        var t: [Double]
    }

    private struct BucketTally: Encodable {
        var total = 0
        var top1 = 0
        var top3 = 0
        var top1Pct: Double { total > 0 ? Double(top1) * 100.0 / Double(total) : 0 }
        var top3Pct: Double { total > 0 ? Double(top3) * 100.0 / Double(total) : 0 }

        mutating func add(hit1: Bool, hit3: Bool) {
            total += 1
            if hit1 { top1 += 1 }
            if hit3 { top3 += 1 }
        }
    }

    private struct EvalReport: Encodable {
        var split: String
        var total: Int
        var top1: Int
        var top1Pct: Double
        var top3: Int
        var top3Pct: Double
        var empty: Int
        var p50Ms: Double
        var p95Ms: Double
        var buckets: [String: BucketTally]
        var missAnatomy: [String: Int]
        var sampleMisses: [String]
    }

    private static func swipeLetters(_ word: String) -> String {
        var out = ""
        out.reserveCapacity(word.count)
        for ch in word.lowercased() {
            if let scalar = ch.unicodeScalars.first, ch.unicodeScalars.count == 1,
               scalar.value >= 97, scalar.value <= 122 {
                out.unicodeScalars.append(scalar)
            }
        }
        return out
    }

    private static func percentile(_ sorted: [Double], _ p: Double) -> Double {
        guard !sorted.isEmpty else { return 0 }
        let idx = min(sorted.count - 1, max(0, Int((Double(sorted.count - 1) * p).rounded())))
        return sorted[idx]
    }

    private func makeEnglishDecoder() throws -> (SwipeDecoder, TypingDecoder.Keys, KeyboardLayout) {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        var decoder = SwipeDecoder(model: model)
        decoder.neverSuggest = TypingDecoder.NeverSuggest(
            OffensiveWords.bundled("en").blocked(allowSwearing: false), model: model
        )
        var extra = SwipeDecoder.ExtraWords()
        extra.add(
            AutocorrectEngine.englishContractions,
            cost: { SwipeDecoder.costOfContraction($0) },
            model: model,
            contractions: true
        )
        decoder.extraWords = extra
        let layout = KeyboardLayout(width: 402, language: .english)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
        return (decoder, keys, layout)
    }

    /// Builds a realistic non-uniform-velocity human swipe through key centres, with optional
    /// start/end drift (in key pitches) and terminal ballistic flick speed vs natural 60 Hz slowdown.
    private static func humanTrajectory(
        _ word: String,
        keys: TypingDecoder.Keys,
        startOffset: CGVector = .zero,
        endOvershootPitches: CGFloat = 0,
        ballisticLift: Bool = false,
        decelerateEndFrames: Int = 0
    ) -> (points: [CGPoint], times: [TimeInterval]) {
        var centres: [CGPoint] = []
        for ch in word.lowercased() where ch != "'" {
            if let c = keys.centres[ch], centres.last != c { centres.append(c) }
        }
        guard centres.count >= 2 else { return ([], []) }
        centres[0] = CGPoint(
            x: centres[0].x + startOffset.dx * keys.pitch.width,
            y: centres[0].y + startOffset.dy * keys.pitch.height
        )
        if endOvershootPitches != 0 {
            let a = centres[centres.count - 2]
            let b = centres[centres.count - 1]
            let dx = b.x - a.x, dy = b.y - a.y
            let len = max(1, hypot(dx, dy))
            centres[centres.count - 1] = CGPoint(
                x: b.x + (dx / len) * endOvershootPitches * keys.pitch.width,
                y: b.y + (dy / len) * endOvershootPitches * keys.pitch.height
            )
        }
        var points = [centres[0]]
        var times: [TimeInterval] = [0]
        for seg in 1..<centres.count {
            let a = centres[seg - 1], b = centres[seg]
            let dist = hypot(b.x - a.x, b.y - a.y)
            let steps = max(4, Int((dist / 7.5).rounded(.up)))
            for s in 1...steps {
                let u = CGFloat(s) / CGFloat(steps)
                let pt = CGPoint(x: a.x + (b.x - a.x) * u, y: a.y + (b.y - a.y) * u)
                // Minimum-jerk human speed profile: faster mid-segment, slower at corners, fast at lift if ballistic.
                let isFinalTail = (seg == centres.count - 1 && u > 0.65)
                let dt: TimeInterval
                if isFinalTail && ballisticLift {
                    dt = 0.0045
                } else {
                    let bell = sin(.pi * Double(u))
                    dt = 0.016 - 0.009 * bell
                }
                points.append(pt)
                times.append(times[times.count - 1] + dt)
            }
        }
        if decelerateEndFrames > 0, points.count >= 2 {
            // Simulate 60 Hz thumb slowdown across the outer 0.28-pitch approach zone without a stationary hold.
            let endPt = points.removeLast()
            _ = times.removeLast()
            let prevPt = points[points.count - 1]
            for f in 1...decelerateEndFrames {
                let frac = CGFloat(f) / CGFloat(decelerateEndFrames)
                let p = CGPoint(x: prevPt.x + (endPt.x - prevPt.x) * frac, y: prevPt.y + (endPt.y - prevPt.y) * frac)
                points.append(p)
                times.append(times[times.count - 1] + 0.017)
            }
        }
        return (points, times)
    }

    func testHumanLiftDecelerationNeverSpawnsSpuriousDoubleLetters() throws {
        let (en, keys, _) = try makeEnglishDecoder()
        // Real 60 Hz human deceleration before lifting on "the", "there", "to", "son", "of" must not
        // misread as "three", "too", "soon", or "off".
        let cases: [(prev: String?, word: String, rival: String)] = [
            (nil, "the", "three"),
            (nil, "there", "three"),
            ("strength", "to", "too"),
            ("a", "son", "soon"),
            ("kind", "of", "off"),
        ]
        for item in cases {
            let (pts, times) = Self.humanTrajectory(item.word, keys: keys, decelerateEndFrames: 4)
            let got = en.decode(pts, times: times, keys: keys, previous: item.prev, startsSentence: item.prev == nil).map(\.text)
            XCTAssertEqual(got.first?.lowercased(), item.word, "60 Hz deceleration on \(item.word) got \(got)")
            XCTAssertNotEqual(got.first?.lowercased(), item.rival)
        }
    }

    func testBallisticOvershootAndContextualBigramTiesResolveCleanly() throws {
        let (en, keys, _) = try makeEnglishDecoder()

        // Ballistic thumb overshoot past final key with prose context ("downside was", "intention to", "in the").
        let wasStroke = Self.humanTrajectory("was", keys: keys, endOvershootPitches: 0.72, ballisticLift: true)
        XCTAssertEqual(en.decode(wasStroke.points, times: wasStroke.times, keys: keys, previous: "city").first?.text, "was")

        let theStroke = Self.humanTrajectory("the", keys: keys, startOffset: CGVector(dx: 0.45, dy: 0.25), ballisticLift: true)
        XCTAssertEqual(en.decode(theStroke.points, times: theStroke.times, keys: keys, previous: "in").first?.text, "the")

        // Geometric midpoint tie between "our" and "out" resolved in opposite directions by preceding word.
        let rKey = try XCTUnwrap(keys.centres["r"])
        let tKey = try XCTUnwrap(keys.centres["t"])
        var ourOutPts = SwipePath.through("ou", keys: keys)
        ourOutPts.append(CGPoint(x: 0.5 * (rKey.x + tKey.x), y: 0.5 * (rKey.y + tKey.y)))
        XCTAssertEqual(en.decode(ourOutPts, keys: keys, previous: "in").first?.text, "our")
        XCTAssertEqual(en.decode(ourOutPts, keys: keys, previous: "find").first?.text, "out")

        let thisPts = SwipePath.through("this", keys: keys, offset: CGVector(dx: keys.pitch.width * 0.22, dy: 0))
        XCTAssertEqual(en.decode(thisPts, keys: keys, previous: "to").first?.text, "this")

        let totPts = SwipePath.through("tot", keys: keys)
        XCTAssertEqual(en.decode(totPts, keys: keys, previous: "the").first?.text, "tot")
    }

    func testSentenceStartContractionsAndSinglePassConfigureWords() throws {
        let suite = "SwipeHumanEval-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let target = FixtureTextTarget()
        target.autocapitalizationType = .sentences
        let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
        ac.setVocabulary(["zephyrword"])
        let engine = FullKeyboardEngine(target: target, autocorrect: ac)
        engine.width = 402
        engine.configureForField()
        let swipe = SwipeTyping(engine: engine, model: try XCTUnwrap(TypingDecoderModel.bundled("en")))

        XCTAssertTrue(engine.swipeStartsSentence)
        target.insertText("Hello ")
        engine.textDidChange()
        XCTAssertFalse(engine.swipeStartsSentence)
        target.insertText("world.")
        engine.textDidChange()
        XCTAssertTrue(engine.swipeStartsSentence)

        let imPts = SwipePath.through("im", keys: engine.swipeKeys)
        let startCands = swipe.decoder.decode(imPts, keys: engine.swipeKeys, startsSentence: true, limit: 8)
        let midCands = swipe.decoder.decode(imPts, keys: engine.swipeKeys, startsSentence: false, limit: 8)
        let startMargin = try XCTUnwrap(startCands.first { $0.text == "in" }?.cost) - XCTUnwrap(startCands.first { $0.text == "I'm" }?.cost)
        let midMargin = try XCTUnwrap(midCands.first { $0.text == "in" }?.cost) - XCTUnwrap(midCands.first { $0.text == "I'm" }?.cost)
        XCTAssertGreaterThan(startMargin, midMargin + 1.0)
        XCTAssertEqual(swipe.decoder.decode(SwipePath.through("zephyrword", keys: engine.swipeKeys), keys: engine.swipeKeys).first?.text, "zephyrword")
    }

    func testReplayGridMapsFutoDesignCentresOntoPortraitKeys() throws {
        let (_, keys, _) = try makeEnglishDecoder()
        let q = try XCTUnwrap(keys.centres["q"])
        let p = try XCTUnwrap(keys.centres["p"])
        let a = try XCTUnwrap(keys.centres["a"])
        let z = try XCTUnwrap(keys.centres["z"])
        let colPitch = (p.x - q.x) / 9
        let rowPitch = (z.y - q.y) / 2
        let mapPoint: (CGFloat, CGFloat) -> CGPoint = { ux, uy in
            CGPoint(x: q.x + (ux * 10 - 0.5) * colPitch, y: q.y + (uy * 3 - 0.5) * rowPitch)
        }
        XCTAssertEqual(mapPoint(0.05, 1.0 / 6.0).x, q.x, accuracy: 0.25)
        XCTAssertEqual(mapPoint(0.95, 1.0 / 6.0).x, p.x, accuracy: 0.25)
        XCTAssertEqual(mapPoint(0.10, 0.5).x, a.x, accuracy: 0.25)
        XCTAssertEqual(mapPoint(0.20, 5.0 / 6.0).x, z.x, accuracy: 0.25)
    }

    func testFutoRealHumanSwipeCorpusEvaluation() throws {
        let env = ProcessInfo.processInfo.environment
        guard let path = env["HEX_FUTO_SWIPE_PATH"] else {
            throw XCTSkip("Set HEX_FUTO_SWIPE_PATH via ios/scripts/eval-futo-swipes.py")
        }
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        let corpus = try JSONDecoder().decode(CorpusFile.self, from: data)
        let (decoder, keys, _) = try makeEnglishDecoder()

        let q = try XCTUnwrap(keys.centres["q"])
        let p = try XCTUnwrap(keys.centres["p"])
        let z = try XCTUnwrap(keys.centres["z"])
        let colPitch = (p.x - q.x) / 9
        let rowPitch = (z.y - q.y) / 2
        let pitchX = Double(keys.pitch.width)
        let pitchY = Double(keys.pitch.height)

        var normCentres: [Character: SwipeDecoder.Vec] = [:]
        for (ch, pt) in keys.centres {
            normCentres[ch] = SwipeDecoder.Vec(x: Double(pt.x) / pitchX, y: Double(pt.y) / pitchY)
        }
        let allCentres = Array(normCentres.values)

        var top1 = 0
        var top3 = 0
        var empty = 0
        var latenciesMs: [Double] = []
        latenciesMs.reserveCapacity(corpus.swipes.count)

        var buckets: [String: BucketTally] = [:]
        var missAnatomy: [String: Int] = [:]
        var sampleMisses: [String] = []

        func recordBucket(_ name: String, hit1: Bool, hit3: Bool) {
            buckets[name, default: BucketTally()].add(hit1: hit1, hit3: hit3)
        }

        for item in corpus.swipes {
            let count = min(item.x.count, min(item.y.count, item.t.count))
            guard count >= 3 else { continue }
            var points: [CGPoint] = []
            var times: [TimeInterval] = []
            var rawVecs: [SwipeDecoder.Vec] = []
            points.reserveCapacity(count)
            times.reserveCapacity(count)
            rawVecs.reserveCapacity(count)

            for idx in 0..<count {
                let pt = CGPoint(
                    x: q.x + (CGFloat(item.x[idx]) * 10 - 0.5) * colPitch,
                    y: q.y + (CGFloat(item.y[idx]) * 3 - 0.5) * rowPitch
                )
                points.append(pt)
                times.append(item.t[idx] / 1_000.0)
                rawVecs.append(SwipeDecoder.Vec(x: Double(pt.x) / pitchX, y: Double(pt.y) / pitchY))
            }

            let t0 = CACurrentMediaTime()
            let candidates = decoder.decode(
                points, times: times, keys: keys,
                previous: item.previous, startsSentence: item.startsSentence, limit: 8
            )
            latenciesMs.append((CACurrentMediaTime() - t0) * 1_000.0)

            let targetLetters = Self.swipeLetters(item.word)
            let candLetters = candidates.map { Self.swipeLetters($0.text) }
            let hit1 = candLetters.first == targetLetters
            let hit3 = candLetters.prefix(3).contains(targetLetters)
            if candidates.isEmpty { empty += 1 }
            if hit1 { top1 += 1 }
            if hit3 { top3 += 1 }

            // Compute word geometry & human kinematics for failure-mode stratification.
            var wordVecs: [SwipeDecoder.Vec] = []
            var hasRepeat = false
            var prevCh: Character?
            for ch in targetLetters {
                if ch == prevCh {
                    hasRepeat = true
                } else if let v = normCentres[ch] {
                    wordVecs.append(v)
                }
                prevCh = ch
            }
            let startDist = wordVecs.first.map { SwipeDecoder.distance($0, rawVecs[0]) } ?? 0
            let endDist = wordVecs.last.map { SwipeDecoder.distance($0, rawVecs[rawVecs.count - 1]) } ?? 0

            var hasAcuteCorner = false
            var hasStraightInterior = false
            if wordVecs.count >= 3 {
                for vIdx in 1..<(wordVecs.count - 1) {
                    let ux = wordVecs[vIdx].x - wordVecs[vIdx - 1].x
                    let uy = wordVecs[vIdx].y - wordVecs[vIdx - 1].y
                    let wx = wordVecs[vIdx + 1].x - wordVecs[vIdx].x
                    let wy = wordVecs[vIdx + 1].y - wordVecs[vIdx].y
                    let lu = (ux * ux + uy * uy).squareRoot()
                    let lw = (wx * wx + wy * wy).squareRoot()
                    if lu > 1e-4, lw > 1e-4 {
                        let cosTurn = (ux * wx + uy * wy) / (lu * lw)
                        if cosTurn <= -0.1736 { hasAcuteCorner = true }       // >= 100 deg bend
                        if cosTurn >= 0.9397 { hasStraightInterior = true }   // <= 20 deg straight
                    }
                }
            }

            var speeds: [Double] = []
            var gestureLen = 0.0
            for idx in 1..<rawVecs.count {
                let ds = SwipeDecoder.distance(rawVecs[idx - 1], rawVecs[idx])
                gestureLen += ds
                let dt = times[idx] - times[idx - 1]
                if ds > 0.01, dt > 1e-4 { speeds.append(ds / dt) }
            }
            speeds.sort()
            let speedRatio: Double = speeds.count >= 6
                ? speeds[Int(Double(speeds.count - 1) * 0.9)] / max(0.1, speeds[Int(Double(speeds.count - 1) * 0.1)])
                : 1.0

            if endDist >= 0.85 { recordBucket("overshoot_or_early_lift", hit1: hit1, hit3: hit3) }
            if startDist >= 0.65 { recordBucket("late_or_offset_touchdown", hit1: hit1, hit3: hit3) }
            if hasAcuteCorner { recordBucket("rounded_acute_corners", hit1: hit1, hit3: hit3) }
            if speedRatio >= 3.0 { recordBucket("non_uniform_velocity", hit1: hit1, hit3: hit3) }
            if targetLetters.count <= 3 { recordBucket("short_2_3_letters", hit1: hit1, hit3: hit3) }
            if hasRepeat { recordBucket("double_letters", hit1: hit1, hit3: hit3) }
            if hasStraightInterior { recordBucket("missing_intermediate_collinear", hit1: hit1, hit3: hit3) }
            if item.previous != nil { recordBucket("bigram_context", hit1: hit1, hit3: hit3) }
            if item.startsSentence { recordBucket("sentence_start", hit1: hit1, hit3: hit3) }

            if !hit1 {
                // Diagnose exact pipeline stage where target lost.
                var idealLen = 0.0
                if wordVecs.count >= 2 {
                    for k in 1..<wordVecs.count { idealLen += SwipeDecoder.distance(wordVecs[k - 1], wordVecs[k]) }
                }
                let startRank = wordVecs.first.map { firstV in
                    allCentres.filter { SwipeDecoder.squared($0, rawVecs[0]) < SwipeDecoder.squared(firstV, rawVecs[0]) - 1e-9 }.count
                } ?? 99
                let endRank = wordVecs.last.map { lastV in
                    allCentres.filter { SwipeDecoder.squared($0, rawVecs[rawVecs.count - 1]) < SwipeDecoder.squared(lastV, rawVecs[rawVecs.count - 1]) - 1e-9 }.count
                } ?? 99
                let maxNear = wordVecs.map { SwipeDecoder.distance(from: $0, toPolyline: rawVecs) }.max() ?? 0
                let lenRatio = gestureLen > 0 ? idealLen / gestureLen : 0

                let gotLetters = candLetters.first ?? ""
                func dedupLetters(_ s: String) -> String {
                    var res = ""
                    for c in s where res.last != c { res.append(c) }
                    return res
                }
                if candidates.isEmpty {
                    missAnatomy["0_empty", default: 0] += 1
                } else if startRank >= decoder.parameters.maxStartKeys || startDist > decoder.parameters.startRadius {
                    missAnatomy["1_start_gate_pruned", default: 0] += 1
                } else if endRank >= decoder.parameters.maxEndKeys || endDist > decoder.parameters.endRadius {
                    missAnatomy["2_end_gate_pruned", default: 0] += 1
                } else if maxNear > decoder.parameters.nearRadius {
                    missAnatomy["3_near_radius_pruned", default: 0] += 1
                } else if wordVecs.count >= 2 && (lenRatio < decoder.parameters.minLengthRatio || lenRatio > decoder.parameters.maxLengthRatio) {
                    missAnatomy["4_length_ratio_pruned", default: 0] += 1
                } else if !hasRepeat && dedupLetters(gotLetters) == dedupLetters(targetLetters) && gotLetters.count > targetLetters.count {
                    missAnatomy["5_spurious_repeat", default: 0] += 1
                } else if hasRepeat && dedupLetters(gotLetters) == dedupLetters(targetLetters) && gotLetters.count < targetLetters.count {
                    missAnatomy["6_missed_repeat", default: 0] += 1
                } else if hit3 {
                    missAnatomy["7_rank_2_or_3_close_loss", default: 0] += 1
                } else if candLetters.contains(targetLetters) {
                    missAnatomy["8_rank_4_to_8_loss", default: 0] += 1
                } else {
                    missAnatomy["9_shortlist_or_rank9plus_loss", default: 0] += 1
                }

                if sampleMisses.count < 80 {
                    let topStr = candidates.prefix(3).map(\.text).joined(separator: "/")
                    sampleMisses.append(String(
                        format: "id=%d prev=%@ word=%@ -> %@ [sD=%.2f eD=%.2f lR=%.2f]",
                        item.id, item.previous ?? "-", item.word, topStr, startDist, endDist, lenRatio
                    ))
                }
            }
        }

        latenciesMs.sort()
        let total = corpus.swipes.count
        let top1Pct = Double(top1) * 100.0 / Double(max(1, total))
        let top3Pct = Double(top3) * 100.0 / Double(max(1, total))
        let p50Ms = Self.percentile(latenciesMs, 0.50)
        let p95Ms = Self.percentile(latenciesMs, 0.95)

        print(String(
            format: "HEX-FUTO-SUMMARY split=%@ total=%d top1=%d (%.2f%%) top3=%d (%.2f%%) empty=%d p50_ms=%.3f p95_ms=%.3f",
            corpus.split, total, top1, top1Pct, top3, top3Pct, empty, p50Ms, p95Ms
        ))
        for key in buckets.keys.sorted() {
            let b = buckets[key]!
            print(String(
                format: "HEX-FUTO-BUCKET name=%@ total=%d top1=%d (%.2f%%) top3=%d (%.2f%%)",
                key, b.total, b.top1, b.top1Pct, b.top3, b.top3Pct
            ))
        }
        for key in missAnatomy.keys.sorted() {
            print("HEX-FUTO-ANATOMY stage=\(key) count=\(missAnatomy[key]!)")
        }

        if let outPath = env["HEX_FUTO_REPORT_OUT"] {
            let report = EvalReport(
                split: corpus.split,
                total: total,
                top1: top1,
                top1Pct: top1Pct,
                top3: top3,
                top3Pct: top3Pct,
                empty: empty,
                p50Ms: p50Ms,
                p95Ms: p95Ms,
                buckets: buckets,
                missAnatomy: missAnatomy,
                sampleMisses: sampleMisses
            )
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            try encoder.encode(report).write(to: URL(fileURLWithPath: outPath))
        }

        if env["HEX_FUTO_ABLATE"] == "1" {
            var stock = SwipeDecoder.Parameters()
            stock.endRadius = 2.1
            stock.maxEndKeys = 8
            stock.shortlist = 80
            stock.band = 0.10
            stock.lmWeight = 1.0
            stock.sentenceStartLmWeight = 1.0
            stock.contextLmWeight = 1.0
            stock.repeatBonus = 6.0
            stock.unexplainedCost = 6.0
            stock.evidenceSigma = 0.35
            stock.loopMaxExtent = 0.85
            stock.endHoldRadius = 0.35
            stock.minHoldSeconds = 0.065
            stock.minHoldDtMultiple = 0
            stock.minHoldPitches = 1.35
            stock.clampShortEvidenceGuard = false
            stock.shortlistUsesPrevious = false
            stock.startProjectionWeight = 0
            stock.projectionWeight = 0
            stock.overshootWeight = 0
            stock.transitWeight = 0
            stock.cornerPull = 0
            stock.returnSymmetryBonus = 0
            stock.contextWeight = 0
            stock.contextMissingPair = 0
            stock.sentenceStartContractionBonus = 0

            func arm(_ name: String, _ mutate: (inout SwipeDecoder.Parameters) -> Void) -> (String, SwipeDecoder.Parameters) {
                var p = stock
                mutate(&p)
                return (name, p)
            }

            let shipped = SwipeDecoder.Parameters()
            let arms: [(String, SwipeDecoder.Parameters)] = [
                ("00_baseline_dev", stock),
                ("01_shipped_pr4", shipped),
                ("02_no_endpoint_projection", {
                    var p = shipped
                    p.startProjectionWeight = 0
                    p.projectionWeight = 0
                    p.overshootWeight = 0
                    p.endRadius = 2.1
                    return p
                }()),
                ("03_no_dtw_band_widen", {
                    var p = shipped
                    p.band = 0.10
                    return p
                }()),
                ("04_no_context_rerank", {
                    var p = shipped
                    p.shortlistUsesPrevious = false
                    p.contextLmWeight = 1.0
                    p.sentenceStartLmWeight = 1.0
                    p.contextWeight = 0
                    p.contextMissingPair = 0
                    p.sentenceStartContractionBonus = 0
                    return p
                }()),
            ]

            for (armName, armParams) in arms {
                var armDecoder = decoder
                armDecoder.parameters = armParams
                var aTop1 = 0, aTop3 = 0, aEmpty = 0
                var aTimes: [Double] = []
                aTimes.reserveCapacity(corpus.swipes.count)
                for item in corpus.swipes {
                    let count = min(item.x.count, min(item.y.count, item.t.count))
                    guard count >= 3 else { continue }
                    let pts = (0..<count).map { idx in
                        CGPoint(
                            x: q.x + (CGFloat(item.x[idx]) * 10 - 0.5) * colPitch,
                            y: q.y + (CGFloat(item.y[idx]) * 3 - 0.5) * rowPitch
                        )
                    }
                    let ts = (0..<count).map { item.t[$0] / 1_000.0 }
                    let t0 = CACurrentMediaTime()
                    let cands = armDecoder.decode(
                        pts, times: ts, keys: keys,
                        previous: item.previous, startsSentence: item.startsSentence, limit: 4
                    )
                    aTimes.append((CACurrentMediaTime() - t0) * 1_000.0)
                    let targetL = Self.swipeLetters(item.word)
                    let candL = cands.map { Self.swipeLetters($0.text) }
                    if cands.isEmpty { aEmpty += 1 }
                    if candL.first == targetL { aTop1 += 1 }
                    if candL.prefix(3).contains(targetL) { aTop3 += 1 }
                }
                aTimes.sort()
                print(String(
                    format: "HEX-FUTO-ABLATION arm=%@ top1=%d (%.2f%%) top3=%d (%.2f%%) empty=%d p50_ms=%.3f p95_ms=%.3f",
                    armName, aTop1, Double(aTop1) * 100.0 / Double(total),
                    aTop3, Double(aTop3) * 100.0 / Double(total),
                    aEmpty, Self.percentile(aTimes, 0.50), Self.percentile(aTimes, 0.95)
                ))
            }
        }

        XCTAssertEqual(total, corpus.count)
    }
}
