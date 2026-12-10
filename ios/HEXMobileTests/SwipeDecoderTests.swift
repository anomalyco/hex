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

    func testTimedJitteredHairpinAndSlowGlideNeverTriggerFalseRepeats() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        var en = SwipeDecoder(model: model)
        var extra = SwipeDecoder.ExtraWords()
        extra.add(
            AutocorrectEngine.englishContractions, cost: { SwipeDecoder.costOfContraction($0) }, model: model, contractions: true
        )
        en.extraWords = extra
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402, language: .english)))
        let pitch = SwipeDecoder.Vec(x: Double(keys.pitch.width), y: Double(keys.pitch.height))
        let pw = Double(keys.pitch.width)

        func jitteredTimed(_ word: String, hz: Double, speedPitchesPerSec: Double, hairpinArcPitch: Double, decelerateTail: Bool = false) -> ([CGPoint], [TimeInterval]) {
            var centres: [CGPoint] = []
            for ch in word where ch != "'" {
                if let c = keys.centres[ch], centres.last != c { centres.append(c) }
            }
            var waypoints: [(pt: CGPoint, slow: Bool)] = [(centres[0], false)]
            for i in 1..<(centres.count - 1) {
                let a = centres[i - 1], b = centres[i], c = centres[i + 1]
                let ux = Double(b.x - a.x), uy = Double(b.y - a.y)
                let wx = Double(c.x - b.x), wy = Double(c.y - b.y)
                let lu = max(1e-6, hypot(ux, uy)), lw = max(1e-6, hypot(wx, wy))
                let cosT = (ux * wx + uy * wy) / (lu * lw)
                if hairpinArcPitch > 0, cosT <= -0.75 {
                    let r = hairpinArcPitch * 0.5 * pw
                    let tx = ux / lu, ty = uy / lu
                    let nx = -ty, ny = tx
                    for s in 0...5 {
                        let phi = -Double.pi / 2 + Double.pi * Double(s) / 5.0
                        waypoints.append((CGPoint(
                            x: Double(b.x) + r * cos(phi) * tx + r * (sin(phi) + 1.0) * nx,
                            y: Double(b.y) + r * cos(phi) * ty + r * (sin(phi) + 1.0) * ny
                        ), true))
                    }
                } else {
                    waypoints.append((b, cosT <= cos(25.0 * .pi / 180.0)))
                }
            }
            waypoints.append((centres[centres.count - 1], false))

            let dt = 1.0 / hz
            var pts: [CGPoint] = [], times: [TimeInterval] = []
            var t = 0.0, sampleIdx = 0
            for seg in 1..<waypoints.count {
                let a = waypoints[seg - 1].pt, b = waypoints[seg].pt
                let scale = (waypoints[seg - 1].slow && waypoints[seg].slow) ? 0.45 : ((waypoints[seg - 1].slow || waypoints[seg].slow) ? 0.75 : 1.0)
                let dist = hypot(Double(b.x - a.x), Double(b.y - a.y))
                let steps = max(1, Int((max(dt, dist / (speedPitchesPerSec * pw * scale)) / dt).rounded()))
                for s in (seg == 1 ? 0 : 1)...steps {
                    let u = Double(s) / Double(steps)
                    // Deterministic ~0.7 pt 2D sensor jitter.
                    let phase = Double(sampleIdx) * 1.9
                    let jx = 0.7 * cos(phase)
                    let jy = 0.7 * sin(phase * 1.37)
                    pts.append(CGPoint(x: Double(a.x) + Double(b.x - a.x) * u + jx, y: Double(a.y) + Double(b.y - a.y) * u + jy))
                    times.append(t)
                    let isTail = decelerateTail && seg == waypoints.count - 1 && u > 0.75
                    t += isTail ? dt * 3.5 : dt
                    sampleIdx += 1
                }
            }
            return (pts, times)
        }

        // 120 Hz and 240 Hz timed hairpin strokes and slow glides with 0.7 pt jitter must neither
        // strip corners nor emit false double-letter loops or dwells.
        let cases: [(word: String, prev: String?, startsSentence: Bool)] = [
            ("typing", "but", false),
            ("updated", nil, true),
            ("stock", nil, false),
            ("word", "the", false),
            ("example", nil, false),
            ("keyboard", "stock", false),
        ]
        for hz in [120.0, 240.0] {
            for item in cases {
                let (pts, times) = jitteredTimed(item.word, hz: hz, speedPitchesPerSec: 8.5, hairpinArcPitch: 0.22)
                let gesture = try XCTUnwrap(SwipeDecoder.Gesture(pts, times: times, pitch: pitch, parameters: en.parameters))
                XCTAssertTrue(gesture.repeats.isEmpty, "\\(item.word) @ \\(Int(hz))Hz spawned false repeats: \\(gesture.repeats)")
                let top = en.decode(pts, times: times, keys: keys, previous: item.prev, startsSentence: item.startsSentence).first?.text
                XCTAssertEqual(top, item.word, "\\(item.word) @ \\(Int(hz))Hz")
            }
            // Slow glide with gradual deceleration before lift-off never doubles the ending or corner.
            for word in ["the", "to", "of", "son"] {
                let (pts, times) = jitteredTimed(word, hz: hz, speedPitchesPerSec: 4.5, hairpinArcPitch: 0.18, decelerateTail: true)
                let gesture = try XCTUnwrap(SwipeDecoder.Gesture(pts, times: times, pitch: pitch, parameters: en.parameters))
                XCTAssertTrue(gesture.repeats.isEmpty, "slow \\(word) @ \\(Int(hz))Hz spawned false repeats: \\(gesture.repeats)")
                XCTAssertEqual(en.decode(pts, times: times, keys: keys).first?.text, word, "slow \\(word) @ \\(Int(hz))Hz")
            }
        }
    }

    func testTimedJitteredDeliberateLoopsRepeatDedupeAndEndpointLogDet() throws {
        let (en, keys) = try decoder(.english)
        let pitch = SwipeDecoder.Vec(x: Double(keys.pitch.width), y: Double(keys.pitch.height))
        let radius = keys.pitch.width * 0.28

        func timedLoop(_ word: String, repeating index: Int, ccw: Bool) -> ([CGPoint], [TimeInterval]) {
            var centres: [CGPoint] = []
            for ch in word {
                if let c = keys.centres[ch], centres.last != c { centres.append(c) }
            }
            let dt = 1.0 / 240.0
            let sign: CGFloat = ccw ? -1 : 1
            var pts = [centres[0]], times: [TimeInterval] = [0]
            var idx = 1
            for (segIdx, (a, b)) in zip(centres, centres.dropFirst()).enumerated() {
                let steps = max(1, Int((hypot(b.x - a.x, b.y - a.y) / 3.0).rounded(.up)))
                for s in 1...steps {
                    let u = CGFloat(s) / CGFloat(steps)
                    let jx = CGFloat(0.6 * cos(Double(idx) * 1.7))
                    let jy = CGFloat(0.6 * sin(Double(idx) * 2.1))
                    pts.append(CGPoint(x: a.x + (b.x - a.x) * u + jx, y: a.y + (b.y - a.y) * u + jy))
                    times.append(times[times.count - 1] + dt)
                    idx += 1
                }
                if segIdx + 1 == index {
                    for s in 1...28 {
                        let theta = sign * (2 * .pi * CGFloat(s)) / 28
                        let jx = CGFloat(0.6 * cos(Double(idx) * 1.7))
                        let jy = CGFloat(0.6 * sin(Double(idx) * 2.1))
                        pts.append(CGPoint(x: b.x + radius * (cos(theta) - 1) + jx, y: b.y + radius * sin(theta) + jy))
                        times.append(times[times.count - 1] + dt)
                        idx += 1
                    }
                }
            }
            return (pts, times)
        }

        // Deliberate 240 Hz jittered micro-loops (both CW and CCW) still decode doubled words.
        for (base, repIdx, expected) in [("to", 1, "too"), ("pol", 1, "pool"), ("ad", 1, "add"), ("of", 1, "off")] {
            for ccw in [false, true] {
                let (pts, times) = timedLoop(base, repeating: repIdx, ccw: ccw)
                let gesture = try XCTUnwrap(SwipeDecoder.Gesture(pts, times: times, pitch: pitch, parameters: en.parameters))
                XCTAssertEqual(gesture.repeats.filter(\.isLoop).count, 1, "\\(expected) ccw=\\(ccw)")
                XCTAssertEqual(en.decode(pts, times: times, keys: keys).first?.text, expected, "\\(expected) ccw=\\(ccw)")
            }
        }

        // Setting loopMaxExtent <= 0 disables loop extraction cleanly without modifying raw points.
        let (tooPts, tooTimes) = timedLoop("to", repeating: 1, ccw: false)
        var disabled = en.parameters
        disabled.loopMaxExtent = 0
        let disabledGesture = try XCTUnwrap(SwipeDecoder.Gesture(tooPts, times: tooTimes, pitch: pitch, parameters: disabled))
        XCTAssertTrue(disabledGesture.repeats.filter(\.isLoop).isEmpty)

        // Multiple RepeatSites near the same repeated-letter vertex never stack above one bonus.
        let verts = [SwipeDecoder.Vec(x: 0, y: 0), SwipeDecoder.Vec(x: 1, y: 0)]
        let sites = [
            SwipeDecoder.RepeatSite(point: SwipeDecoder.Vec(x: 1, y: 0), strength: 0.6, isLoop: true),
            SwipeDecoder.RepeatSite(point: SwipeDecoder.Vec(x: 1, y: 0), strength: 1.0, isLoop: true),
            SwipeDecoder.RepeatSite(point: SwipeDecoder.Vec(x: 1.05, y: 0), strength: 0.9, isLoop: false),
        ]
        let credit = verts.withUnsafeBufferPointer { buf in
            SwipeDecoder.repeatScore(buf.baseAddress!, count: buf.count, mask: 1 << 1, repeats: sites, bonus: 6.5)
        }
        XCTAssertEqual(credit, 6.5, accuracy: 1e-9)

        // Log-determinant normalization penalizes wider-variance Gaussians at the centre and keeps geo == cost delta.
        let tight = SwipeDecoder.KeyGaussian(muX: 0, muY: 0, sigmaX: 0.22, sigmaY: 0.16, rho: 0)
        let wide = SwipeDecoder.KeyGaussian(muX: 0, muY: 0, sigmaX: 0.40, sigmaY: 0.20, rho: 0)
        let rawCentres = [SwipeDecoder.Vec(x: 0, y: 0), SwipeDecoder.Vec(x: 0, y: 0)]
        var scored: [(word: Int, firstKey: Int, lastKey: Int, geo: Double, cost: Double)] = [
            (0, 0, 0, 5.0, 12.0),
            (1, 1, 0, 5.0, 12.0),
        ]
        SwipeDecoder.applyAnisotropicEndpointCosts(
            &scored, rawCentres: rawCentres, gaussians: [tight, wide],
            start: SwipeDecoder.Vec(x: 0, y: 0), end: SwipeDecoder.Vec(x: 0, y: 0), weight: 1.0
        )
        XCTAssertLessThan(scored[0].cost, scored[1].cost, "tighter Gaussian must score lower at its own centre")
        XCTAssertEqual(scored[0].geo - 5.0, scored[0].cost - 12.0, accuracy: 1e-12)
        XCTAssertEqual(scored[1].geo - 5.0, scored[1].cost - 12.0, accuracy: 1e-12)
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

    func testSwipeNeuralBlendCaseSensitiveProperNounsSpellingsAndOwnWords() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        // Case-sensitive snapshot matching HexTypingLM's BPE behaviour where proper nouns and
        // mixed-case model spellings have far higher probability than lowercase forms.
        let table: [String: Double] = [
            "Monday": -3.2, "monday": -11.5,
            "January": -3.6,
            "Thailand": -4.8,
            "Toronto": -5.1,
            "London": -3.9,
            "Mary": -4.2,
            "iPhone": -3.4, "iphone": -10.8,
            "the": -1.8,
        ]
        let snapshot = TypingLMSnapshot(contextKey: "see you on", prefetchMS: 2.1) { word, rarity in
            // Enforce the rarity guard just like KeyboardNeuralLM: reject prefix-like "mart".
            if word.lowercased() == "mart", let rarity, rarity > 10.0 { return nil }
            return table[word]
        }
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "monday", model: model, in: snapshot), -3.2)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "january", model: model, in: snapshot), -3.6)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "thailand", model: model, in: snapshot), -4.8)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "toronto", model: model, in: snapshot), -5.1)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "london", model: model, in: snapshot), -3.9)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "mary", model: model, in: snapshot), -4.2)
        XCTAssertEqual(SwipeNeuralBlend.logProb(of: "iphone", model: model, spelling: "iPhone", in: snapshot), -3.4)
        XCTAssertNil(SwipeNeuralBlend.logProb(of: "mart", model: model, in: snapshot), "prefix-token rarity guard")

        // Neural blend flips "noonday" -> "monday" and "garland" -> "thailand".
        let dayCandidates = [
            SwipeDecoder.Candidate(text: "noonday", cost: 16.0, geo: 2.0, lm: 14.0, lmWeight: 1.45),
            SwipeDecoder.Candidate(text: "monday", cost: 17.5, geo: 3.0, lm: 11.8, lmWeight: 1.45),
        ]
        let (dayRanked, _) = SwipeNeuralBlend.rank(
            dayCandidates, model: model, snapshot: snapshot, rareNameCost: 4.0,
            isRareName: { _ in false }, spelling: { _ in nil }
        )
        XCTAssertEqual(dayRanked.first?.text, "monday")

        // User's own out-of-model word at rank 1 cannot be buried by a rival's neural boost.
        let ownCandidates = [
            SwipeDecoder.Candidate(text: "zephyrterm", cost: 10.0, geo: 0.4, lm: 11.9, lmWeight: 1.45, isOwnWord: true),
            SwipeDecoder.Candidate(text: "the", cost: 10.5, geo: 6.0, lm: 5.5, lmWeight: 1.45, isOwnWord: false),
        ]
        let (ownRanked, _) = SwipeNeuralBlend.rank(
            ownCandidates, model: model, snapshot: snapshot, rareNameCost: 4.0,
            isRareName: { _ in false }, spelling: { _ in nil }
        )
        XCTAssertEqual(ownRanked.first?.text, "zephyrterm", "custom own word stays rank 1")

        // In-model own word is never penalised by an unlikely neural probability.
        let penSnap = TypingLMSnapshot(contextKey: "ctx") { word, _ in word.lowercased() == "monday" ? -17.0 : nil }
        let (ownInModel, _) = SwipeNeuralBlend.rank(
            [SwipeDecoder.Candidate(text: "Monday", cost: 10.0, geo: 1.0, lm: 7.25, lmWeight: 1.45, isOwnWord: true)],
            model: model, snapshot: penSnap, rareNameCost: 4.0,
            isRareName: { _ in false }, spelling: { _ in nil }
        )
        XCTAssertEqual(ownInModel.first?.cost, 10.0, "own word is never penalised")
    }

    func testSwipeDecoderProperNounsAndModernWords() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let decoder = SwipeDecoder(model: model)
        let layout = KeyboardLayout(width: 402, language: .english)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
        let probes: [(word: String, previous: String?)] = [
            ("monday", "on"), ("tuesday", "on"), ("wednesday", "on"), ("thursday", "on"),
            ("friday", "on"), ("saturday", "on"), ("sunday", "on"),
            ("january", "in"), ("february", "in"), ("december", "in"),
            ("thailand", "to"), ("london", "in"), ("paris", "in"), ("toronto", "in"), ("tokyo", "in"),
            ("chatgpt", "use"), ("iphone", "my"), ("opencode", "use"),
        ]
        for probe in probes {
            XCTAssertNotNil(model.index(of: probe.word), "\(probe.word) exists in en.hextm")
            let path = SwipePath.through(probe.word, keys: keys)
            let readings = decoder.decode(path, keys: keys, previous: probe.previous, limit: 16).map(\.text)
            XCTAssertTrue(readings.contains(probe.word), "\(probe.word) after \(probe.previous ?? "<nil>") missing from top 16: \(readings)")
            XCTAssertEqual(readings.first, probe.word, "\(probe.word) clean swipe should be rank 1, got \(readings.prefix(5))")
        }
        // "claude" & "mary"/"marry" are in the decoder's top-16 candidate pool for neural ranking.
        let claude = decoder.decode(SwipePath.through("claude", keys: keys), keys: keys, previous: "ask", limit: 16).map(\.text)
        XCTAssertTrue(claude.contains("claude"), "claude in top 16: \(claude)")
        let mary = decoder.decode(SwipePath.through("mary", keys: keys), keys: keys, previous: "to", limit: 16).map(\.text)
        XCTAssertTrue(mary.contains("mary") && mary.contains("marry"), "mary & marry in top 16: \(mary)")
    }

    /// Opt-in live `HexTypingLM-38M` swipe A/B benchmark and `α` sweep.
    /// Set `HEX_TYPING_LM_DIR` to a compiled `.mlmodelc` + `tokenizer.json` folder, and optionally
    /// `HEX_SWIPE_TSV` to comma-separated `lang:path:maxSentences` entries.
    func testSwipeNeuralLMRealModelABBenchmark() throws {
        let env = ProcessInfo.processInfo.environment
        guard env["HEX_TYPING_LM_DIR"]?.isEmpty == false,
              let installed = TypingLMModelStore.installed() else {
            throw XCTSkip("Set HEX_TYPING_LM_DIR to run the live HexTypingLM-38M swipe A/B benchmark")
        }
        let suite = "SwipeLMEval-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let lm = KeyboardNeuralLM(execution: .immediate, locate: { installed }, shared: nil, local: defaults, requiresNeuralEngine: false)
        lm.warmUp()
        lm.waitUntilIdle()
        XCTAssertEqual(lm.status, .ready, "model status: \(lm.status)")

        let checker = SystemTextChecker(language: "en_US")
        checker.warmUp()
        let enModel = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let ac = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        ac.contextModel = enModel
        ac.decoder = TypingDecoder(model: enModel)

        // Probe UITextChecker capitalization for B646 / B539 proper nouns on this iOS runtime.
        let capProbes = ["london", "thailand", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "december", "paris", "toronto", "tokyo", "mary", "claude", "ruth", "kent", "york"]
        let capResults = capProbes.map { w -> String in
            let cap = w.prefix(1).uppercased() + w.dropFirst()
            let lowOK = checker.isWordValid(w)
            let capOK = checker.isWordValid(cap)
            let rep = ac.replacementOnSpace(beforeInput: "such as: " + w, field: .text, autocorrectionType: .default)?.replacement ?? w
            return "\(w):(low=\(lowOK),cap=\(capOK),fix=\(rep))"
        }
        print("CAP-PROBE " + capResults.joined(separator: " "))
        let acNoSpatial = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        acNoSpatial.contextModel = enModel
        let repNoSpatial = acNoSpatial.replacementOnSpace(beforeInput: "such as: london", field: .text, autocorrectionType: .default)?.replacement ?? "<nil>"
        let acOff = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        acOff.isEnabled = false
        let repACOff = acOff.replacementOnSpace(beforeInput: "such as: london", field: .text, autocorrectionType: .default)?.replacement ?? "<nil>"
        let guessesLondon = checker.guesses(for: "london").prefix(5).joined(separator: ",")
        let gbChecker = SystemTextChecker(language: "en_GB")
        let gbLow = gbChecker.isWordValid("london"), gbCap = gbChecker.isWordValid("London")
        print("B646-PROBE noSpatial=\(repNoSpatial) acOff=\(repACOff) guesses=[\(guessesLondon)] en_GB=(low=\(gbLow),cap=\(gbCap))")

        // Targeted multi-sentence context & proper-noun suite (clean + drifted strokes).
        let layout = KeyboardLayout(width: 402, language: .english)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
        let decoder = SwipeDecoder(model: enModel)
        func driftedPath(_ word: String, startShift: CGVector = .zero, endShift: CGVector = .zero, midShift: CGVector = .zero) -> [CGPoint] {
            var pts = SwipePath.through(word, keys: keys)
            guard pts.count >= 2 else { return pts }
            let pw = keys.pitch.width, ph = keys.pitch.height
            let last = pts.count - 1
            for i in pts.indices {
                let u = CGFloat(i) / CGFloat(last)
                let wStart = max(0, 1 - u * 4)
                let wEnd = max(0, (u - 0.75) * 4)
                let wMid = sin(u * .pi)
                pts[i].x += (startShift.dx * wStart + endShift.dx * wEnd + midShift.dx * wMid) * pw
                pts[i].y += (startShift.dy * wStart + endShift.dy * wEnd + midShift.dy * wMid) * ph
            }
            return pts
        }
        struct ContextCase {
            let label: String
            let left: String
            let expected: String
            let path: [CGPoint]
            let isProper: Bool
        }
        let contextCases: [ContextCase] = [
            .init(label: "monday_clean", left: "see you on ", expected: "monday", path: SwipePath.through("monday", keys: keys), isProper: true),
            .init(label: "monday_driftN", left: "see you on ", expected: "monday", path: driftedPath("monday", startShift: CGVector(dx: -0.65, dy: 0)), isProper: true),
            .init(label: "tuesday", left: "meeting on ", expected: "tuesday", path: SwipePath.through("tuesday", keys: keys), isProper: true),
            .init(label: "wednesday", left: "due on ", expected: "wednesday", path: SwipePath.through("wednesday", keys: keys), isProper: true),
            .init(label: "thursday", left: "dinner on ", expected: "thursday", path: SwipePath.through("thursday", keys: keys), isProper: true),
            .init(label: "friday", left: "ready by ", expected: "friday", path: SwipePath.through("friday", keys: keys), isProper: true),
            .init(label: "january", left: "starting in ", expected: "january", path: SwipePath.through("january", keys: keys), isProper: true),
            .init(label: "february", left: "born in ", expected: "february", path: SwipePath.through("february", keys: keys), isProper: true),
            .init(label: "december", left: "snow in ", expected: "december", path: SwipePath.through("december", keys: keys), isProper: true),
            .init(label: "thailand_clean", left: "flying to ", expected: "thailand", path: SwipePath.through("thailand", keys: keys), isProper: true),
            .init(label: "thailand_driftG", left: "flying to ", expected: "thailand", path: driftedPath("thailand", startShift: CGVector(dx: 0.0, dy: 0.85)), isProper: true),
            .init(label: "thailand_garland", left: "vacation in ", expected: "thailand", path: driftedPath("garland", startShift: CGVector(dx: 0.0, dy: -0.45)), isProper: true),
            .init(label: "london_clean", left: "trip to ", expected: "london", path: SwipePath.through("london", keys: keys), isProper: true),
            .init(label: "paris_clean", left: "flight to ", expected: "paris", path: SwipePath.through("paris", keys: keys), isProper: true),
            .init(label: "toronto_clean", left: "driving to ", expected: "toronto", path: SwipePath.through("toronto", keys: keys), isProper: true),
            .init(label: "tokyo_clean", left: "landing in ", expected: "tokyo", path: SwipePath.through("tokyo", keys: keys), isProper: true),
            .init(label: "mary_context", left: "Mary called earlier so I will talk to ", expected: "mary", path: SwipePath.through("mary", keys: keys), isProper: true),
            .init(label: "mary_talk_to", left: "talk to ", expected: "mary", path: SwipePath.through("mary", keys: keys), isProper: true),
            .init(label: "marry_want_to", left: "I want to ", expected: "marry", path: SwipePath.through("marry", keys: keys), isProper: false),
            .init(label: "iphone_my", left: "charging my ", expected: "iphone", path: SwipePath.through("iphone", keys: keys), isProper: true),
            .init(label: "chatgpt_ask", left: "ask ", expected: "chatgpt", path: SwipePath.through("chatgpt", keys: keys), isProper: true),
            .init(label: "type_this", left: "please type ", expected: "this", path: driftedPath("this", midShift: CGVector(dx: 0.35, dy: 0.0)), isProper: false),
            .init(label: "this_message", left: "type this ", expected: "message", path: driftedPath("message", midShift: CGVector(dx: -0.35, dy: 0.35)), isProper: false),
            .init(label: "message_with", left: "type this message ", expected: "with", path: driftedPath("with", startShift: CGVector(dx: 0.65, dy: 0)), isProper: false),
            .init(label: "with_it", left: "type this message with ", expected: "it", path: SwipePath.through("it", keys: keys), isProper: false),
            .init(label: "these_days", left: "things are busy ", expected: "these", path: SwipePath.through("these", keys: keys), isProper: false),
            .init(label: "those_guys", left: "who are ", expected: "those", path: driftedPath("those", midShift: CGVector(dx: -0.2, dy: 0)), isProper: false),
            .init(label: "monday_after_comma", left: "Thanks for the update, see you ", expected: "monday", path: driftedPath("monday", startShift: CGVector(dx: -0.5, dy: 0)), isProper: true),
            .init(label: "january_ctx", left: "Our lease renews every year in ", expected: "january", path: SwipePath.through("january", keys: keys), isProper: true),
            .init(label: "thailand_ctx", left: "We booked flights to Bangkok in ", expected: "thailand", path: driftedPath("thailand", startShift: CGVector(dx: 0.0, dy: 0.9)), isProper: true),
            .init(label: "off_vs_of", left: "please turn the lights ", expected: "off", path: SwipePath.through("of", keys: keys), isProper: false),
        ]
        var offHit = 0, onHit = 0, offProp = 0, onProp = 0, propTotal = 0
        for c in contextCases {
            let prev = AutocorrectEngine.previousWord(c.left, token: "")
            let base = decoder.decode(c.path, keys: keys, previous: prev, limit: 8)
            let wide = decoder.decode(c.path, keys: keys, previous: prev, limit: SwipeNeuralBlend.candidateLimit)
            lm.prefetchBoundary(leftContext: c.left)
            let snap = lm.snapshot(leftContext: c.left)
            let (offRanked, _) = SwipeNeuralBlend.rank(base, model: enModel, snapshot: nil, rareNameCost: 4.0, isRareName: { _ in false }, spelling: { ac.modelSpelling(of: $0) })
            let (onRanked, _) = SwipeNeuralBlend.rank(wide, model: enModel, snapshot: snap, rareNameCost: 4.0, isRareName: { _ in false }, spelling: { ac.modelSpelling(of: $0) })
            let o1 = offRanked.first?.text ?? "<nil>"
            let n1 = onRanked.first?.text ?? "<nil>"
            if c.isProper { propTotal += 1 }
            if o1 == c.expected { offHit += 1; if c.isProper { offProp += 1 } }
            if n1 == c.expected { onHit += 1; if c.isProper { onProp += 1 } }
            if o1 != n1 || n1 != c.expected {
                let topWide = wide.prefix(4).map { item -> String in
                    let lp = snap.flatMap { SwipeNeuralBlend.logProb(of: item.text, model: enModel, spelling: ac.modelSpelling(of: item.text.lowercased()), in: $0) }
                    return String(format: "%@(c=%.2f,g=%.2f,lm=%.2f,lp=%@)", item.text, item.cost, item.geo, item.lm, lp.map { String(format: "%.2f", $0) } ?? "M")
                }.joined(separator: " ")
                print("CTX-CASE \(c.label): exp=\(c.expected) off=\(o1) on=\(n1) [\(topWide)]")
            }
        }
        print("CTX-SUMMARY total=\(contextCases.count) off=\(offHit)/\(contextCases.count) on=\(onHit)/\(contextCases.count) proper_off=\(offProp)/\(propTotal) proper_on=\(onProp)/\(propTotal)")

        guard let tsvSpec = env["HEX_SWIPE_TSV"], !tsvSpec.isEmpty else { return }
        let sweepMode = env["HEX_SWIPE_SWEEP"] == "1"
        struct SweepCfg { let name: String; let weight: Double; let mode: String; let boost: Double; let pen: Double; let dz: Double }
        let configs: [SweepCfg] = sweepMode
            ? [
                .init(name: "off", weight: 0, mode: "off", boost: 0, pen: 0, dz: 0),
                .init(name: "raw_w0.55", weight: 0.55, mode: "raw", boost: 4.5, pen: 5.5, dz: 0),
                .init(name: "raw_w0.65_p3", weight: 0.65, mode: "raw", boost: 5.0, pen: 3.0, dz: 0),
                .init(name: "raw_w0.65_p2", weight: 0.65, mode: "raw", boost: 5.0, pen: 2.0, dz: 0),
                .init(name: "raw_w0.65_b3p2", weight: 0.65, mode: "raw", boost: 3.0, pen: 2.0, dz: 0),
                .init(name: "anc_w0.55", weight: 0.55, mode: "anc", boost: 18, pen: 18, dz: 99),
                .init(name: "anc_w0.65", weight: 0.65, mode: "anc", boost: 18, pen: 18, dz: 99),
                .init(name: "anc_w0.75", weight: 0.75, mode: "anc", boost: 18, pen: 18, dz: 99),
                .init(name: "anc_w0.65_dz3", weight: 0.65, mode: "anc", boost: 5.0, pen: 4.0, dz: 3.0),
                .init(name: "anc_w0.65_dz4", weight: 0.65, mode: "anc", boost: 5.0, pen: 4.0, dz: 4.0),
                .init(name: "anc_w0.75_dz3.5", weight: 0.75, mode: "anc", boost: 5.0, pen: 4.0, dz: 3.5),
            ]
            : [
                .init(name: "off", weight: 0, mode: "off", boost: 0, pen: 0, dz: 0),
                .init(name: "on_default", weight: SwipeNeuralBlend.weight, mode: "default", boost: SwipeNeuralBlend.maxBoost, pen: SwipeNeuralBlend.maxPenalty, dz: 0),
            ]
        for entry in tsvSpec.split(separator: ",") {
            let parts = entry.split(separator: ":").map(String.init)
            guard parts.count >= 2 else { continue }
            let langCode = parts[0]
            let filePath = parts[1]
            let maxSentences = parts.count >= 3 ? (Int(parts[2]) ?? 200) : 200
            let lang: KeyboardLanguage = switch langCode {
            case "es": .spanish
            case "fr": .french
            case "de": .german
            default: .english
            }
            guard let model = TypingDecoderModel.bundled(langCode) else { continue }
            var dec = SwipeDecoder(model: model)
            if lang == .english {
                var extra = SwipeDecoder.ExtraWords()
                extra.add(AutocorrectEngine.englishContractions, cost: { SwipeDecoder.costOfContraction($0) }, model: model, contractions: true)
                dec.extraWords = extra
            }
            let lLayout = KeyboardLayout(width: 402, language: lang)
            guard let lKeys = TypingDecoder.Keys(layout: lLayout) else { continue }
            let topLeftChar: Character = lang == .french ? "a" : "q"
            guard let topLeftCentre = lKeys.centres[topLeftChar] else { continue }
            let originX = topLeftCentre.x - 0.5 * lKeys.pitch.width
            let originY = topLeftCentre.y - 0.5 * lKeys.pitch.height

            let content = try String(contentsOfFile: filePath, encoding: .utf8)
            var currentSent = -1
            var sentCount = 0
            var leftWords: [String] = []
            var totalWords = 0
            var midSentWords = 0
            var hits = [Int](repeating: 0, count: configs.count)
            var midHits = [Int](repeating: 0, count: configs.count)
            var offMs: [Double] = []
            var onMs: [Double] = []
            var gains = 0, losses = 0
            var sampleGains: [String] = [], sampleLosses: [String] = []
            let spellingLookup: (String) -> String? = lang == .english
                ? { HexWordList.bundled("en", "spellings")?.text(of: $0) }
                : { _ in nil }

            for rawLine in content.split(separator: "\n") {
                if rawLine.hasPrefix("#") { continue }
                let cols = rawLine.split(separator: "\t", omittingEmptySubsequences: false)
                guard cols.count >= 5, let sentID = Int(cols[0]) else { continue }
                if sentID != currentSent {
                    if currentSent >= 0 { sentCount += 1 }
                    if sentCount >= maxSentences { break }
                    currentSent = sentID
                    leftWords.removeAll(keepingCapacity: true)
                }
                let word = String(cols[2])
                let prev = cols[3].isEmpty ? nil : String(cols[3])
                let inDict = model.index(of: word.lowercased()) != nil || (lang == .english && AutocorrectEngine.englishContractions.contains(where: { $0.lowercased() == word.lowercased() }))
                let leftStr = leftWords.isEmpty ? "" : leftWords.joined(separator: " ") + " "
                leftWords.append(word)
                guard inDict else { continue }

                var pts: [CGPoint] = []
                var ts: [TimeInterval] = []
                for token in cols[4].split(separator: " ") {
                    let xyz = token.split(separator: ",")
                    guard xyz.count == 3, let x = Double(xyz[0]), let y = Double(xyz[1]), let t = Double(xyz[2]) else { continue }
                    pts.append(CGPoint(x: originX + CGFloat(x) * lKeys.pitch.width, y: originY + CGFloat(y) * lKeys.pitch.height))
                    ts.append(t)
                }
                guard pts.count >= 2 else { continue }

                let t0 = CACurrentMediaTime()
                let baseCands = dec.decode(pts, times: ts, keys: lKeys, previous: prev, startsSentence: prev == nil, limit: 8)
                offMs.append((CACurrentMediaTime() - t0) * 1000)

                var snap: TypingLMSnapshot?
                if !leftStr.isEmpty {
                    lm.prefetchBoundary(leftContext: leftStr)
                    snap = lm.snapshot(leftContext: leftStr)
                }
                let t1 = CACurrentMediaTime()
                let wideCands = snap != nil
                    ? dec.decode(pts, times: ts, keys: lKeys, previous: prev, startsSentence: prev == nil, limit: SwipeNeuralBlend.candidateLimit)
                    : baseCands
                let defaultOn = SwipeNeuralBlend.rank(wideCands, model: model, snapshot: snap, rareNameCost: 0, isRareName: { _ in false }, spelling: spellingLookup).candidates
                onMs.append((CACurrentMediaTime() - t1) * 1000)

                totalWords += 1
                let isMid = !leftStr.isEmpty
                if isMid { midSentWords += 1 }
                let targetLower = word.lowercased()
                for (ci, cfg) in configs.enumerated() {
                    let top: String?
                    if cfg.mode == "off" {
                        top = baseCands.first?.text.lowercased()
                    } else if cfg.mode == "default" {
                        top = defaultOn.first?.text.lowercased()
                    } else if cfg.mode == "raw" {
                        top = SwipeNeuralBlend.rank(
                            wideCands, model: model, snapshot: snap, rareNameCost: 0,
                            isRareName: { _ in false }, spelling: spellingLookup,
                            weight: cfg.weight, maxBoost: cfg.boost, maxPenalty: cfg.pen
                        ).candidates.first?.text.lowercased()
                    } else if let snap {
                        // Anchor-shifted single-token blend with optional deadzone residual vs multi-token.
                        var anchorRaw: Double?
                        var lps: [Double?] = []
                        lps.reserveCapacity(wideCands.count)
                        for item in wideCands {
                            let lp = SwipeNeuralBlend.logProb(of: item.text, model: model, spelling: spellingLookup(item.text.lowercased()), in: snap)
                            lps.append(lp)
                            if anchorRaw == nil, let lp {
                                anchorRaw = min(TypingLMBlend.cap, max(0, -lp)) - item.lm
                            }
                        }
                        let shift: Double
                        if let a = anchorRaw {
                            let resid: Double = if a < -cfg.dz { max(-cfg.boost, a + cfg.dz) }
                                else if a > cfg.dz { min(cfg.pen, a - cfg.dz) }
                                else { 0 }
                            shift = a - resid
                        } else {
                            shift = 0
                        }
                        var bestText: String?
                        var bestCost = Double.infinity
                        for (idx, item) in wideCands.enumerated() {
                            var c = item.cost
                            if let lp = lps[idx] {
                                let raw = min(TypingLMBlend.cap, max(0, -lp)) - item.lm
                                c += item.lmWeight * cfg.weight * (raw - shift)
                            }
                            if c < bestCost { bestCost = c; bestText = item.text.lowercased() }
                        }
                        top = bestText
                    } else {
                        top = baseCands.first?.text.lowercased()
                    }
                    if top == targetLower {
                        hits[ci] += 1
                        if isMid { midHits[ci] += 1 }
                    }
                }
                let oTop = baseCands.first?.text.lowercased() ?? ""
                let nTop = defaultOn.first?.text.lowercased() ?? ""
                if oTop != nTop {
                    if nTop == targetLower {
                        gains += 1
                        if sampleGains.count < 8 { sampleGains.append("\(oTop)->\(nTop)") }
                    } else if oTop == targetLower {
                        losses += 1
                        if sampleLosses.count < 8 { sampleLosses.append("\(oTop)->\(nTop)") }
                    }
                }
            }
            offMs.sort()
            onMs.sort()
            func pct(_ a: [Double], _ p: Double) -> Double { a.isEmpty ? 0 : a[min(a.count - 1, Int(Double(a.count - 1) * p))] }
            let summary = configs.enumerated().map { i, cfg in
                let allP = totalWords > 0 ? Double(hits[i]) * 100 / Double(totalWords) : 0
                let midP = midSentWords > 0 ? Double(midHits[i]) * 100 / Double(midSentWords) : 0
                return String(format: "%@=%.2f%%(mid=%.2f%%,%d/%d)", cfg.name, allP, midP, hits[i], totalWords)
            }.joined(separator: " | ")
            print(String(format: "TSV-AB lang=%@ file=%@ sents=%d words=%d mid=%d off_p50=%.2fms off_p95=%.2fms on_p50=%.2fms on_p95=%.2fms gains=%d losses=%d %@ | +[%@] -[%@]",
                         langCode, URL(fileURLWithPath: filePath).lastPathComponent, sentCount, totalWords, midSentWords,
                         pct(offMs, 0.5), pct(offMs, 0.95), pct(onMs, 0.5), pct(onMs, 0.95),
                         gains, losses, summary, sampleGains.joined(separator: ","), sampleLosses.joined(separator: ",")))
        }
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
