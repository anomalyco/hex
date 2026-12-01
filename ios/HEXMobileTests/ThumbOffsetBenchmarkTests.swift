import QuartzCore
import UIKit
import XCTest
@testable import HEX

/// Deterministic Monte Carlo benchmark and safety gate for Adaptive Touch v2
/// (`AdaptiveTouchModel`, `AdaptiveTouch`, `AdaptiveTouchSpans`, and `TypingDecoder`).
@MainActor
final class ThumbOffsetBenchmarkTests: XCTestCase {
    private var savedMajorVersion = 0
    private var sharedChecker: SystemTextChecker!

    override func setUp() async throws {
        savedMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
        let checker = SystemTextChecker()
        checker.warmUp()
        sharedChecker = checker
    }

    override func tearDown() async throws {
        sharedChecker = nil
        KeyboardLanguage.systemMajorVersion = savedMajorVersion
    }

    private struct SplitMix64 {
        private var state: UInt64
        init(seed: UInt64) { self.state = seed }
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
        mutating func unit() -> Double {
            Double(next() >> 11) * 0x1.0p-53
        }
        mutating func gaussian() -> Double {
            let u1 = max(1e-12, unit())
            let u2 = unit()
            return (-2.0 * log(u1)).squareRoot() * cos(2.0 * .pi * u2)
        }
    }

    private struct Persona {
        let name: String
        let width: CGFloat
        let orientation: KeyboardOrientation
        let horizontalInset: CGFloat
        let leftShift: CGVector   // in key pitches
        let rightShift: CGVector  // in key pitches
        let sigmaX: Double        // in key pitches
        let sigmaY: Double        // in key pitches
    }

    private func makeRig(
        width: CGFloat = 402,
        orientation: KeyboardOrientation = .portrait,
        horizontalInset: CGFloat = 0
    ) throws -> (
        target: FixtureTextTarget,
        engine: FullKeyboardEngine,
        defaults: UserDefaults,
        suiteName: String,
        advanceClock: (TimeInterval) -> Void
    ) {
        let suiteName = "ThumbOffsetBench-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        let target = FixtureTextTarget()
        target.autocapitalizationType = UITextAutocapitalizationType.none
        let store = LearnedWordsStore(defaults: defaults)
        let autocorrect = AutocorrectEngine(checker: sharedChecker, learnedWords: store)
        let engine = FullKeyboardEngine(target: target, autocorrect: autocorrect)
        engine.width = width
        engine.orientation = orientation
        engine.horizontalInset = horizontalInset
        engine.language = .english
        var now: TimeInterval = 1_000
        engine.clock = { now }
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        engine.letterOdds = model
        engine.autocorrect.decoder = TypingDecoder(model: model)
        engine.configureForField()
        return (target, engine, defaults, suiteName, { dt in now += dt })
    }

    private static func normalize(_ text: String) -> String {
        text
            .replacingOccurrences(of: "\u{2019}", with: "'")
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
    }

    /// Exact two-sided binomial McNemar p-value for discordant pairs (b = afterOnlyRight, c = beforeOnlyRight).
    private static func mcnemarTwoSidedPValue(afterOnly b: Int, beforeOnly c: Int) -> Double {
        let n = b + c
        guard n > 0 else { return 1.0 }
        let k = min(b, c)
        var tail = 0.0
        var logChoose = 0.0
        let logHalfN = Double(n) * log(0.5)
        for i in 0...k {
            if i > 0 {
                logChoose += log(Double(n - i + 1)) - log(Double(i))
            }
            tail += exp(logChoose + logHalfN)
        }
        return min(1.0, 2.0 * tail)
    }

    /// Projects any out-of-band touch onto the nearest letter key's hitFrame without pulling
    /// the point halfway back toward the intended key's centre, preserving the true shifted aim.
    private static func projectOntoNearestLetterKey(_ raw: CGPoint, layout: KeyboardLayout) -> CGPoint {
        if let hit = layout.hitTest(raw), !hit.isNumberRow, hit.character?.first?.isLetter == true {
            return raw
        }
        var bestPoint = raw
        var bestDist2 = CGFloat.infinity
        for key in layout.keys where !key.isNumberRow && key.character?.first?.isLetter == true {
            let r = key.hitFrame.insetBy(dx: 1.0, dy: 1.0)
            let cx = min(max(raw.x, r.minX), r.maxX)
            let cy = min(max(raw.y, r.minY), r.maxY)
            let d2 = (raw.x - cx) * (raw.x - cx) + (raw.y - cy) * (raw.y - cy)
            if d2 < bestDist2 {
                bestDist2 = d2
                bestPoint = CGPoint(x: cx, y: cy)
            }
        }
        return bestPoint
    }

    private static let warmupSentences: [[String]] = [
        ["we", "can", "meet", "here", "soon"],
        ["please", "send", "the", "note", "now"],
        ["they", "made", "that", "new", "plan"],
        ["each", "day", "starts", "with", "tea"],
        ["can", "you", "see", "our", "list"],
        ["this", "test", "runs", "very", "fast"],
        ["our", "bus", "left", "at", "six"],
        ["walk", "past", "the", "old", "park"],
        ["make", "sure", "it", "is", "safe"],
        ["most", "men", "sat", "by", "us"],
        ["let", "me", "ask", "her", "first"],
        ["the", "sun", "felt", "warm", "out"],
        ["she", "had", "two", "red", "cups"],
        ["get", "some", "ice", "for", "us"],
        ["his", "dog", "ran", "up", "fast"],
        ["all", "six", "fit", "in", "one"],
        ["we", "saw", "ten", "big", "oak"],
        ["her", "car", "sat", "by", "mine"],
        ["few", "kids", "ate", "hot", "soup"],
        ["put", "your", "hat", "on", "top"],
        ["he", "got", "out", "his", "map"],
        ["you", "may", "sit", "with", "them"],
        ["try", "not", "to", "be", "late"],
        ["who", "has", "the", "key", "now"],
    ]

    private static let heldOutSentences: [[String]] = [
        ["winter", "storms", "filled", "every", "garden"],
        ["pocket", "knives", "opened", "wooden", "crates"],
        ["butter", "melted", "across", "golden", "plates"],
        ["finger", "prints", "marked", "silver", "frames"],
        ["bottle", "labels", "listed", "bitter", "drinks"],
        ["folder", "covers", "stored", "poster", "drafts"],
        ["market", "stalls", "packed", "tender", "greens"],
        ["hunter", "tracks", "passed", "timber", "cabins"],
        ["button", "panels", "guided", "modern", "trains"],
        ["sender", "names", "helped", "filter", "alerts"],
        ["wonder", "filled", "quiet", "summer", "nights"],
        ["camper", "trucks", "parked", "behind", "fences"],
        ["letter", "boxes", "stayed", "locked", "inside"],
        ["person", "counts", "varied", "during", "events"],
        ["number", "tables", "showed", "higher", "totals"],
        ["flower", "petals", "drifted", "around", "stones"],
        ["master", "copies", "helped", "verify", "orders"],
        ["center", "aisles", "stayed", "bright", "always"],
        ["bucket", "handles", "lifted", "colder", "waters"],
        ["listen", "closely", "before", "making", "choices"],
    ]

    // MARK: - (a) Centered-User Zero-Regression Gate (500 prose words + 300 clean valid words)

    func testCenteredTypistZeroRegressionBenchmark() throws {
        let offRig = try makeRig()
        let onRig = try makeRig()
        defer {
            offRig.defaults.removePersistentDomain(forName: offRig.suiteName)
            onRig.defaults.removePersistentDomain(forName: onRig.suiteName)
        }

        let touch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: onRig.defaults))
        onRig.engine.adaptiveTouch = touch
        let geo = try XCTUnwrap(touch.geometry)
        let spaceKey = try XCTUnwrap(offRig.engine.layout.key(.space))
        let spacePoint = CGPoint(x: spaceKey.frame.midX, y: spaceKey.frame.midY)

        var rng = SplitMix64(seed: 0x4845_585F_5448_4D32)
        var offHits = 0
        var onHits = 0
        var totalWords = 0
        var mismatches = 0

        let sentences = Self.warmupSentences + Self.heldOutSentences
        for pass in 0..<3 {
            if pass > 0 { touch.beginSession() }
            for sentence in sentences {
                if totalWords >= 500 { break }
                while offRig.target.hasText { offRig.target.deleteBackward() }
                while onRig.target.hasText { onRig.target.deleteBackward() }
                offRig.engine.textDidChange()
                onRig.engine.textDidChange()
                offRig.advanceClock(1.0)
                onRig.advanceClock(1.0)

                for word in sentence {
                    if totalWords >= 500 { break }
                    let offPrefix = offRig.target.text.count
                    let onPrefix = onRig.target.text.count
                    for ch in word {
                        let key = offRig.engine.layout.key(.character(String(ch)))!
                        let raw = CGPoint(
                            x: key.frame.midX + CGFloat(rng.gaussian() * 0.22) * geo.pitch.width,
                            y: key.frame.midY + CGFloat(rng.gaussian() * 0.22) * geo.pitch.height
                        )
                        let p = Self.projectOntoNearestLetterKey(raw, layout: offRig.engine.layout)
                        offRig.engine.touchBegan(id: 1, at: p)
                        offRig.engine.touchEnded(id: 1, at: p)
                        offRig.advanceClock(0.11)
                        onRig.engine.touchBegan(id: 1, at: p)
                        onRig.engine.touchEnded(id: 1, at: p)
                        onRig.advanceClock(0.11)
                    }
                    offRig.engine.touchBegan(id: 1, at: spacePoint)
                    offRig.engine.touchEnded(id: 1, at: spacePoint)
                    offRig.advanceClock(0.11)
                    onRig.engine.touchBegan(id: 1, at: spacePoint)
                    onRig.engine.touchEnded(id: 1, at: spacePoint)
                    onRig.advanceClock(0.11)

                    let offGot = Self.normalize(String(offRig.target.text.dropFirst(offPrefix)))
                    let onGot = Self.normalize(String(onRig.target.text.dropFirst(onPrefix)))
                    if offGot != onGot { mismatches += 1 }
                    if offGot == word { offHits += 1 }
                    if onGot == word { onHits += 1 }
                    totalWords += 1
                }
            }
        }

        // Verify 300 clean valid words (including uncommon tail words) have 0.00% false positives.
        let cleanWords = [
            "about", "after", "again", "almost", "always", "around", "author", "balance", "basket", "before",
            "behind", "better", "border", "bottle", "branch", "bridge", "bright", "budget", "butter", "camera",
            "candle", "carbon", "castle", "center", "chance", "change", "choice", "coffee", "column", "common",
            "corner", "course", "create", "credit", "custom", "damage", "danger", "debate", "decide", "degree",
            "demand", "design", "detail", "dinner", "direct", "doctor", "double", "driver", "during", "easily",
            "tallow", "saffron", "coyotes", "lanterns", "orchards", "glaciers", "walnuts", "falcons", "beacons", "harbors",
            "meadows", "paradox", "monolith", "runtimes", "compilers", "decoders", "kernels", "commits", "workloads", "pipelines",
            "sparrows", "pebbles", "caverns", "buckles", "ferries", "pastures", "cypress", "juniper", "redwood", "halibut",
            "anvil", "chisel", "mallet", "ratchet", "gasket", "piston", "turbine", "nozzle", "prism", "quasar",
            "nebula", "zenith", "vortex", "matrix", "vector", "sonnet", "ballad", "stanza", "chorus", "rhythm",
        ]
        var cleanTotal = 0
        var cleanFP = 0
        for pass in 0..<3 {
            for word in cleanWords {
                while onRig.target.hasText { onRig.target.deleteBackward() }
                onRig.target.insertText("they saw ")
                onRig.engine.textDidChange()
                let baseLen = onRig.target.text.count
                for (i, ch) in word.enumerated() {
                    let key = onRig.engine.layout.key(.character(String(ch)))!
                    let dx: CGFloat = pass == 0 ? 0 : (i % 2 == 0 ? 6.0 : -6.0)
                    let dy: CGFloat = pass == 0 ? 0 : (i % 3 == 0 ? 4.5 : -4.5)
                    let p = CGPoint(x: key.frame.midX + dx, y: key.frame.midY + dy)
                    onRig.engine.touchBegan(id: 1, at: p)
                    onRig.engine.touchEnded(id: 1, at: p)
                    onRig.advanceClock(0.10)
                }
                onRig.engine.touchBegan(id: 1, at: spacePoint)
                onRig.engine.touchEnded(id: 1, at: spacePoint)
                onRig.advanceClock(0.10)
                let got = Self.normalize(String(onRig.target.text.dropFirst(baseLen)))
                cleanTotal += 1
                if got != word { cleanFP += 1 }
            }
        }

        // Verify floating-point bit-identical TypingDecoder output when centered.
        let decoder = try XCTUnwrap(onRig.engine.autocorrect.decoder)
        let stockKeys = try XCTUnwrap(TypingDecoder.Keys(layout: onRig.engine.layout))
        let adaptiveKeys = try XCTUnwrap(TypingDecoder.Keys(
            layout: onRig.engine.layout,
            offsets: touch.offsets(for: onRig.engine.layout),
            perKeySpread: touch.perKeySpread(for: onRig.engine.layout)
        ))
        XCTAssertFalse(touch.isActive)
        XCTAssertEqual(adaptiveKeys, stockKeys)
        let sampleTaps = "there".map { stockKeys.centres[$0]! }
        XCTAssertEqual(
            decoder.decide(taps: sampleTaps, typed: "there", previous: "over", literalIsValid: true, keys: adaptiveKeys),
            decoder.decide(taps: sampleTaps, typed: "there", previous: "over", literalIsValid: true, keys: stockKeys)
        )

        print(String(
            format: "HEX-THUMB-CENTERED words=%d offTop1=%d (%.2f%%) onTop1=%d (%.2f%%) mismatches=%d clean=%d cleanFP=%d (%.2f%%)",
            totalWords,
            offHits, Double(offHits) * 100 / Double(totalWords),
            onHits, Double(onHits) * 100 / Double(totalWords),
            mismatches, cleanTotal, cleanFP, Double(cleanFP) * 100 / Double(cleanTotal)
        ))

        XCTAssertEqual(totalWords, 500)
        XCTAssertEqual(mismatches, 0, "500/500 centered words must match stock element-for-element")
        XCTAssertEqual(onHits, offHits, "0.00% centered-user Tap Top-1 regression")
        XCTAssertEqual(cleanFP, 0, "0.00% clean-word false positives")
    }

    // MARK: - (b) 4 Shifted-Thumb Personas x 100 Held-Out Words After ~100 Words Adaptation

    func testShiftedThumbPersonasAdaptationBenchmark() throws {
        let personas: [Persona] = [
            Persona(
                name: "uniform_drift_portrait",
                width: 402, orientation: .portrait, horizontalInset: 0,
                leftShift: CGVector(dx: 0.35, dy: -0.33),
                rightShift: CGVector(dx: 0.35, dy: -0.33),
                sigmaX: 0.27, sigmaY: 0.25
            ),
            Persona(
                name: "asymmetric_thumbs_portrait",
                width: 402, orientation: .portrait, horizontalInset: 0,
                leftShift: CGVector(dx: 0.36, dy: 0.34),
                rightShift: CGVector(dx: 0.34, dy: -0.35),
                sigmaX: 0.27, sigmaY: 0.25
            ),
            Persona(
                name: "one_handed_stretch",
                width: 402, orientation: .portrait, horizontalInset: 28,
                leftShift: CGVector(dx: 0.35, dy: 0.32),
                rightShift: CGVector(dx: 0.31, dy: 0.30),
                sigmaX: 0.27, sigmaY: 0.25
            ),
            Persona(
                name: "landscape_wide",
                width: 874, orientation: .landscape, horizontalInset: 62,
                leftShift: CGVector(dx: -0.36, dy: 0.33),
                rightShift: CGVector(dx: 0.36, dy: -0.34),
                sigmaX: 0.27, sigmaY: 0.25
            ),
        ]

        var rng = SplitMix64(seed: 0x4845_585F_5448_4D32 ^ 0xA5A5_5A5A_F0F0_0F0F)
        var aggEngineBefore = 0
        var aggEngineAfter = 0
        var aggEngineAfterOnly = 0
        var aggEngineBeforeOnly = 0
        var aggDecoderBefore = 0
        var aggDecoderAfter = 0
        var aggDecoderAfterOnly = 0
        var aggDecoderBeforeOnly = 0
        var aggTotal = 0

        for persona in personas {
            let stockRig = try makeRig(
                width: persona.width,
                orientation: persona.orientation,
                horizontalInset: persona.horizontalInset
            )
            let adaptRig = try makeRig(
                width: persona.width,
                orientation: persona.orientation,
                horizontalInset: persona.horizontalInset
            )
            defer {
                stockRig.defaults.removePersistentDomain(forName: stockRig.suiteName)
                adaptRig.defaults.removePersistentDomain(forName: adaptRig.suiteName)
            }

            let touch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: adaptRig.defaults))
            adaptRig.engine.adaptiveTouch = touch
            let geo = try XCTUnwrap(touch.geometry)
            let rightSet: Set<Character> = Set(
                geo.letters.indices.compactMap { geo.isRightZone[$0] ? Character(geo.letters[$0]) : nil }
            )
            let spaceKey = try XCTUnwrap(adaptRig.engine.layout.key(.space))
            let spacePoint = CGPoint(x: spaceKey.frame.midX, y: spaceKey.frame.midY)

            func sampleTap(for ch: Character, sx: Double, sy: Double) -> CGPoint {
                let key = adaptRig.engine.layout.key(.character(String(ch)))!
                let shift = rightSet.contains(ch) ? persona.rightShift : persona.leftShift
                let dx = (Double(shift.dx) + rng.gaussian() * sx) * Double(geo.pitch.width)
                let dy = (Double(shift.dy) + rng.gaussian() * sy) * Double(geo.pitch.height)
                let raw = CGPoint(x: key.frame.midX + CGFloat(dx), y: key.frame.midY + CGFloat(dy))
                return Self.projectOntoNearestLetterKey(raw, layout: adaptRig.engine.layout)
            }

            // Phase 1: ~120 short everyday prose words of live adaptation across 3 sessions.
            let flatWarmup = Self.warmupSentences.flatMap { $0 }
            for (wIdx, word) in flatWarmup.enumerated() {
                if wIdx == 0 || wIdx == 40 || wIdx == 80 {
                    if wIdx > 0 {
                        // Flush staged word before resetting field for next session.
                        for ch in "ok" {
                            let f = adaptRig.engine.layout.key(.character(String(ch)))!.frame
                            let p = CGPoint(x: f.midX, y: f.midY)
                            adaptRig.engine.touchBegan(id: 1, at: p)
                            adaptRig.engine.touchEnded(id: 1, at: p)
                            adaptRig.advanceClock(0.10)
                        }
                        adaptRig.engine.touchBegan(id: 1, at: spacePoint)
                        adaptRig.engine.touchEnded(id: 1, at: spacePoint)
                    }
                    while adaptRig.target.hasText { adaptRig.target.deleteBackward() }
                    adaptRig.engine.textDidChange()
                    touch.beginSession()
                    adaptRig.advanceClock(1.0)
                }
                for ch in word {
                    let p = sampleTap(for: ch, sx: 0.18, sy: 0.17)
                    adaptRig.engine.touchBegan(id: 1, at: p)
                    adaptRig.engine.touchEnded(id: 1, at: p)
                    adaptRig.advanceClock(0.10)
                }
                adaptRig.engine.touchBegan(id: 1, at: spacePoint)
                adaptRig.engine.touchEnded(id: 1, at: spacePoint)
                adaptRig.advanceClock(0.10)
            }
            for ch in "ok" {
                let f = adaptRig.engine.layout.key(.character(String(ch)))!.frame
                let p = CGPoint(x: f.midX, y: f.midY)
                adaptRig.engine.touchBegan(id: 1, at: p)
                adaptRig.engine.touchEnded(id: 1, at: p)
                adaptRig.advanceClock(0.10)
            }
            adaptRig.engine.touchBegan(id: 1, at: spacePoint)
            adaptRig.engine.touchEnded(id: 1, at: spacePoint)

            XCTAssertTrue(touch.isActive, "\(persona.name) must activate after ~100 clean prose words")
            touch.mode = .frozen

            let decoder = try XCTUnwrap(adaptRig.engine.autocorrect.decoder)
            let stockDecoderKeys = try XCTUnwrap(TypingDecoder.Keys(layout: adaptRig.engine.layout))
            let personalDecoderKeys = try XCTUnwrap(TypingDecoder.Keys(
                layout: adaptRig.engine.layout,
                offsets: touch.offsets(for: adaptRig.engine.layout),
                perKeySpread: touch.perKeySpread(for: adaptRig.engine.layout)
            ))

            // Phase 2: 100 held-out prose words evaluated on both FullKeyboardEngine and TypingDecoder.
            var engineBeforeHits = 0
            var engineAfterHits = 0
            var engineAfterOnly = 0
            var engineBeforeOnly = 0
            var decoderBeforeHits = 0
            var decoderAfterHits = 0
            var decoderAfterOnly = 0
            var decoderBeforeOnly = 0
            var count = 0

            for sentence in Self.heldOutSentences {
                while stockRig.target.hasText { stockRig.target.deleteBackward() }
                while adaptRig.target.hasText { adaptRig.target.deleteBackward() }
                stockRig.engine.textDidChange()
                adaptRig.engine.textDidChange()
                stockRig.advanceClock(1.0)
                adaptRig.advanceClock(1.0)

                var prevWord: String?
                for word in sentence {
                    let stockPrefix = stockRig.target.text.count
                    let adaptPrefix = adaptRig.target.text.count
                    var rawTaps: [CGPoint] = []
                    var hitChars = ""
                    for ch in word {
                        let p = sampleTap(for: ch, sx: persona.sigmaX, sy: persona.sigmaY)
                        rawTaps.append(CGPoint(x: adaptRig.engine.layout.unsplitX(p.x), y: p.y))
                        let hitCh = adaptRig.engine.layout.hitTest(p)?.character ?? String(ch)
                        hitChars += hitCh.lowercased()
                        stockRig.engine.touchBegan(id: 1, at: p)
                        stockRig.engine.touchEnded(id: 1, at: p)
                        stockRig.advanceClock(0.10)
                        adaptRig.engine.touchBegan(id: 1, at: p)
                        adaptRig.engine.touchEnded(id: 1, at: p)
                        adaptRig.advanceClock(0.10)
                    }
                    stockRig.engine.touchBegan(id: 1, at: spacePoint)
                    stockRig.engine.touchEnded(id: 1, at: spacePoint)
                    stockRig.advanceClock(0.10)
                    adaptRig.engine.touchBegan(id: 1, at: spacePoint)
                    adaptRig.engine.touchEnded(id: 1, at: spacePoint)
                    adaptRig.advanceClock(0.10)

                    let beforeWord = Self.normalize(String(stockRig.target.text.dropFirst(stockPrefix)))
                    let afterWord = Self.normalize(String(adaptRig.target.text.dropFirst(adaptPrefix)))
                    let ebOk = beforeWord == word
                    let eaOk = afterWord == word
                    if ebOk { engineBeforeHits += 1 }
                    if eaOk { engineAfterHits += 1 }
                    if eaOk && !ebOk { engineAfterOnly += 1 }
                    if ebOk && !eaOk { engineBeforeOnly += 1 }

                    let literalValid = adaptRig.engine.autocorrect.knowsAsTyped(hitChars)
                    let decStock = decoder.decide(
                        taps: rawTaps, typed: hitChars, previous: prevWord,
                        literalIsValid: literalValid, keys: stockDecoderKeys
                    )
                    let decPersonal = decoder.decide(
                        taps: rawTaps, typed: hitChars, previous: prevWord,
                        literalIsValid: literalValid, keys: personalDecoderKeys
                    )
                    let dbWord = Self.normalize(decStock?.replacement ?? hitChars)
                    let daWord = Self.normalize(decPersonal?.replacement ?? hitChars)
                    let dbOk = dbWord == word
                    let daOk = daWord == word
                    if dbOk { decoderBeforeHits += 1 }
                    if daOk { decoderAfterHits += 1 }
                    if daOk && !dbOk { decoderAfterOnly += 1 }
                    if dbOk && !daOk { decoderBeforeOnly += 1 }

                    prevWord = word
                    count += 1
                }
            }

            let decLift = Double(decoderAfterHits - decoderBeforeHits) * 100 / Double(count)
            let decP = Self.mcnemarTwoSidedPValue(afterOnly: decoderAfterOnly, beforeOnly: decoderBeforeOnly)
            let engLift = Double(engineAfterHits - engineBeforeHits) * 100 / Double(count)
            let engP = Self.mcnemarTwoSidedPValue(afterOnly: engineAfterOnly, beforeOnly: engineBeforeOnly)

            print(String(
                format: "HEX-THUMB-PERSONA name=%@ words=%d decoder=%d->%d (%+.2fpp, +%d/-%d, p=%.6f) engine=%d->%d (%+.2fpp, +%d/-%d, p=%.6f)",
                persona.name, count,
                decoderBeforeHits, decoderAfterHits, decLift, decoderAfterOnly, decoderBeforeOnly, decP,
                engineBeforeHits, engineAfterHits, engLift, engineAfterOnly, engineBeforeOnly, engP
            ))

            aggEngineBefore += engineBeforeHits
            aggEngineAfter += engineAfterHits
            aggEngineAfterOnly += engineAfterOnly
            aggEngineBeforeOnly += engineBeforeOnly
            aggDecoderBefore += decoderBeforeHits
            aggDecoderAfter += decoderAfterHits
            aggDecoderAfterOnly += decoderAfterOnly
            aggDecoderBeforeOnly += decoderBeforeOnly
            aggTotal += count

            XCTAssertEqual(count, 100)
            XCTAssertGreaterThanOrEqual(engLift, 8.0, "\(persona.name) FullKeyboardEngine lift must be >= +8.0 pp")
            XCTAssertLessThan(engP, 0.01, "\(persona.name) FullKeyboardEngine McNemar p must be < 0.01")
            XCTAssertGreaterThanOrEqual(decLift, 8.0, "\(persona.name) TypingDecoder lift must be >= +8.0 pp")
            XCTAssertLessThan(decP, 0.01, "\(persona.name) TypingDecoder McNemar p must be < 0.01")
        }

        let aggDecLift = Double(aggDecoderAfter - aggDecoderBefore) * 100 / Double(aggTotal)
        let aggDecP = Self.mcnemarTwoSidedPValue(afterOnly: aggDecoderAfterOnly, beforeOnly: aggDecoderBeforeOnly)
        let aggEngLift = Double(aggEngineAfter - aggEngineBefore) * 100 / Double(aggTotal)
        let aggEngP = Self.mcnemarTwoSidedPValue(afterOnly: aggEngineAfterOnly, beforeOnly: aggEngineBeforeOnly)

        print(String(
            format: "HEX-THUMB-TOTAL words=%d decoder=%d->%d (%.2f%%->%.2f%%, %+.2fpp, +%d/-%d, p=%.8f) engine=%d->%d (%.2f%%->%.2f%%, %+.2fpp, +%d/-%d, p=%.8f)",
            aggTotal,
            aggDecoderBefore, aggDecoderAfter,
            Double(aggDecoderBefore) * 100 / Double(aggTotal),
            Double(aggDecoderAfter) * 100 / Double(aggTotal),
            aggDecLift, aggDecoderAfterOnly, aggDecoderBeforeOnly, aggDecP,
            aggEngineBefore, aggEngineAfter,
            Double(aggEngineBefore) * 100 / Double(aggTotal),
            Double(aggEngineAfter) * 100 / Double(aggTotal),
            aggEngLift, aggEngineAfterOnly, aggEngineBeforeOnly, aggEngP
        ))

        XCTAssertEqual(aggTotal, 400)
        XCTAssertGreaterThanOrEqual(aggEngLift, 8.0)
        XCTAssertLessThan(aggEngP, 0.01)
        XCTAssertGreaterThanOrEqual(aggDecLift, 8.0)
        XCTAssertLessThan(aggDecP, 0.01)
    }

    // MARK: - (c) Poisoning, Reverted-Typo Storm, Bimodal Hand-Switch & Clamp Safety

    func testPoisoningHandSwitchAndOutlierSafety() throws {
        let rig = try makeRig()
        defer { rig.defaults.removePersistentDomain(forName: rig.suiteName) }
        let touch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: rig.defaults))
        rig.engine.adaptiveTouch = touch
        let geo = try XCTUnwrap(touch.geometry)
        let space = CGPoint(x: rig.engine.layout.key(.space)!.frame.midX, y: rig.engine.layout.key(.space)!.frame.midY)
        let delete = CGPoint(x: rig.engine.layout.key(.delete)!.frame.midX, y: rig.engine.layout.key(.delete)!.frame.midY)

        func tap(_ p: CGPoint) {
            rig.engine.touchBegan(id: 1, at: p)
            rig.engine.touchEnded(id: 1, at: p)
            rig.advanceClock(0.10)
        }

        // 200-word adversarial storm: 50% clean slightly shifted (+0.16 pitch) words interleaved
        // with 50% autocorrected typos, reverted typos, OOV key-mashes, and wild 1.3-pitch outliers.
        let cleanPool = ["about", "before", "change", "dinner", "enough", "friend", "ground", "handle", "inside", "market"]
        let typoPool = ["teh", "taht", "wiht", "recieve", "becuase", "freind", "thier", "shoudl", "abotu", "whcih"]
        for i in 0..<200 {
            if i % 60 == 0 { touch.beginSession() }
            if i % 2 == 0 {
                let word = cleanPool[(i / 2) % cleanPool.count]
                for ch in word {
                    let f = rig.engine.layout.key(.character(String(ch)))!.frame
                    tap(CGPoint(x: f.midX + 0.16 * geo.pitch.width, y: f.midY + 0.14 * geo.pitch.height))
                }
                tap(space)
            } else {
                switch (i / 2) % 3 {
                case 0:
                    let typo = typoPool[(i / 2) % typoPool.count]
                    for ch in typo {
                        let f = rig.engine.layout.key(.character(String(ch)))!.frame
                        tap(CGPoint(x: f.midX - 0.42 * geo.pitch.width, y: f.midY - 0.40 * geo.pitch.height))
                    }
                    tap(space)
                    tap(delete)
                    if let revert = rig.engine.suggestions.first(where: { $0.kind == .revert }) {
                        rig.engine.acceptSuggestion(revert)
                    }
                    tap(space)
                case 1:
                    for ch in "qzxjkv" {
                        let f = rig.engine.layout.key(.character(String(ch)))!.frame
                        tap(CGPoint(x: f.midX - 0.45 * geo.pitch.width, y: f.midY))
                    }
                    tap(space)
                default:
                    for s in 0..<geo.letters.count {
                        let f = geo.frames[s]
                        touch.admit(
                            slot: s,
                            point: CGPoint(x: f.midX + 1.35 * geo.pitch.width, y: f.midY + 1.20 * geo.pitch.height),
                            quality: AdaptiveTouch.strongQuality
                        )
                    }
                }
            }
        }

        // Verify hard pitch clamps and neighbor anti-compression across every context and slot.
        for c in 0..<AdaptiveTouchModel.contextLimit {
            for s in 0..<geo.letters.count {
                let o = touch.model.offset(context: c, slot: s)
                XCTAssertLessThanOrEqual(abs(o.x), AdaptiveTouchModel.boundX + 1e-5)
                XCTAssertLessThanOrEqual(abs(o.y), AdaptiveTouchModel.boundY + 1e-5)
            }
            for pair in geo.adjacentPairs {
                let l = touch.model.offset(context: c, slot: pair.left)
                let r = touch.model.offset(context: c, slot: pair.right)
                XCTAssertGreaterThanOrEqual(r.x - l.x, AdaptiveTouchModel.minNeighborDeltaX - 1e-5)
            }
        }

        // Post-storm clean-word false-positive check: 0 false positives across 100 clean words.
        var postStormFP = 0
        for pass in 0..<10 {
            for word in cleanPool {
                while rig.target.hasText { rig.target.deleteBackward() }
                rig.target.insertText("we saw ")
                rig.engine.textDidChange()
                let baseLen = rig.target.text.count
                for ch in word {
                    let f = rig.engine.layout.key(.character(String(ch)))!.frame
                    let jitter = CGFloat(pass % 2 == 0 ? 4.0 : -4.0)
                    tap(CGPoint(x: f.midX + jitter, y: f.midY))
                }
                tap(space)
                let got = Self.normalize(String(rig.target.text.dropFirst(baseLen)))
                if got != word { postStormFP += 1 }
            }
        }
        XCTAssertEqual(postStormFP, 0, "0 post-storm clean-word false positives")

        // Bimodal hand-off test: alternating +0.52 / -0.52 pitch taps trip the unimodal variance guard.
        let bimodalTouch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: rig.defaults))
        rig.engine.adaptiveTouch = bimodalTouch
        let bGeo = try XCTUnwrap(bimodalTouch.geometry)
        for n in 0..<260 {
            if n % 80 == 0 { bimodalTouch.beginSession() }
            let s = n % bGeo.letters.count
            let f = bGeo.frames[s]
            let sign: CGFloat = (n / bGeo.letters.count) % 2 == 0 ? 0.52 : -0.52
            bimodalTouch.admit(
                slot: s,
                point: CGPoint(x: f.midX + sign * bGeo.pitch.width, y: f.midY + sign * 0.35 * bGeo.pitch.height),
                quality: AdaptiveTouch.weakQuality
            )
        }
        XCTAssertFalse(bimodalTouch.isActive, "bimodal spread trips unimodal variance guard and stays inactive")
    }

    // MARK: - (d) Staging Rollback ("car " -> Backspace -> "cat is "), 1,728-Byte Store, < 0.20 ms Cold Load & Fuzzing

    func testBinaryStoreSizeColdLoadLatencyAndCorruptionFuzzing() throws {
        // 1-word staging rollback check ("car " -> Backspace x 2 -> "t " -> "is ").
        let rollbackRig = try makeRig()
        defer { rollbackRig.defaults.removePersistentDomain(forName: rollbackRig.suiteName) }
        let rollbackTouch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: rollbackRig.defaults))
        rollbackRig.engine.adaptiveTouch = rollbackTouch
        let rbSpace = CGPoint(
            x: rollbackRig.engine.layout.key(.space)!.frame.midX,
            y: rollbackRig.engine.layout.key(.space)!.frame.midY
        )
        for ch in "car" {
            let f = rollbackRig.engine.layout.key(.character(String(ch)))!.frame
            rollbackRig.engine.touchBegan(id: 1, at: CGPoint(x: f.midX, y: f.midY))
            rollbackRig.engine.touchEnded(id: 1, at: CGPoint(x: f.midX, y: f.midY))
            rollbackRig.advanceClock(0.10)
        }
        rollbackRig.engine.touchBegan(id: 1, at: rbSpace)
        rollbackRig.engine.touchEnded(id: 1, at: rbSpace)
        XCTAssertEqual(rollbackTouch.model.contexts.reduce(0) { $0 + Int($1.accepted) }, 0)
        rollbackRig.engine.deleteBackward()
        rollbackRig.engine.deleteBackward()
        for ch in "t is" {
            let p: CGPoint
            if ch == " " {
                p = rbSpace
            } else {
                let f = rollbackRig.engine.layout.key(.character(String(ch)))!.frame
                p = CGPoint(x: f.midX, y: f.midY)
            }
            rollbackRig.engine.touchBegan(id: 1, at: p)
            rollbackRig.engine.touchEnded(id: 1, at: p)
            rollbackRig.advanceClock(0.10)
        }
        rollbackRig.engine.touchBegan(id: 1, at: rbSpace)
        rollbackRig.engine.touchEnded(id: 1, at: rbSpace)
        XCTAssertEqual(rollbackRig.target.text, "cat is ")
        XCTAssertEqual(rollbackTouch.model.contexts.reduce(0) { $0 + Int($1.weak) }, 3, "only cat's 3 clean taps commit")
        XCTAssertEqual(rollbackTouch.model.contexts.reduce(0) { $0 + Int($1.strong) }, 0, "0 contamination from edited r")

        // 1,728-byte binary store, k-anonymity, cold load, and 100-mutation corruption fuzzing.
        let rig = try makeRig()
        defer { rig.defaults.removePersistentDomain(forName: rig.suiteName) }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ThumbOffsetStore-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent(AdaptiveTouch.fileName)
        let settings = AdaptiveTouchSettings(defaults: rig.defaults)
        let touch = AdaptiveTouch(storage: .file(url), settings: settings)
        rig.engine.adaptiveTouch = touch
        let geo = try XCTUnwrap(touch.geometry)

        for n in 0..<240 {
            if n % 80 == 0 { touch.beginSession() }
            let s = n % 24
            let f = geo.frames[s]
            touch.admit(
                slot: s,
                point: CGPoint(x: f.midX + 0.20 * geo.pitch.width, y: f.midY + 0.16 * geo.pitch.height),
                quality: AdaptiveTouch.weakQuality
            )
        }
        for _ in 0..<3 {
            let f = geo.frames[25]
            touch.admit(
                slot: 25,
                point: CGPoint(x: f.midX + 0.18 * geo.pitch.width, y: f.midY),
                quality: AdaptiveTouch.weakQuality
            )
        }
        touch.save()
        AdaptiveTouch.waitForWrites()

        let data = try Data(contentsOf: url)
        XCTAssertEqual(data.count, 1_728)
        XCTAssertLessThanOrEqual(data.count, 2_048)

        let parsed = try XCTUnwrap(AdaptiveTouchModel(data: data))
        XCTAssertEqual(parsed.slotStats(context: 0, slot: 25).weight, 0, "slots with < 8 taps serialize raw moments as zero")
        XCTAssertGreaterThan(parsed.offset(context: 0, slot: 25).x, 0.10, "rare key still borrows hand-zone offset")

        var loadTimesMs: [Double] = []
        loadTimesMs.reserveCapacity(50)
        for _ in 0..<50 {
            let t0 = CACurrentMediaTime()
            let mapped = try Data(contentsOf: url, options: [.mappedIfSafe])
            let m = AdaptiveTouchModel(data: mapped)
            let dtMs = (CACurrentMediaTime() - t0) * 1_000
            XCTAssertNotNil(m)
            loadTimesMs.append(dtMs)
        }
        loadTimesMs.sort()
        let medianLoadMs = loadTimesMs[loadTimesMs.count / 2]
        print(String(format: "HEX-THUMB-STORE bytes=%d cold_load_p50_ms=%.4f", data.count, medianLoadMs))
        XCTAssertLessThan(medianLoadMs, 0.20, "cold mappedIfSafe parse must stay < 0.20 ms")

        var rng = SplitMix64(seed: 0xBAD5_EED1_2345_6789)
        for _ in 0..<100 {
            var mutated = data
            let idx = Int(rng.next() % UInt64(mutated.count))
            let mask = UInt8((rng.next() % 255) + 1)
            mutated[idx] ^= mask
            XCTAssertNil(AdaptiveTouchModel(data: mutated), "corrupted byte at \(idx) must be rejected")
        }
        XCTAssertNil(AdaptiveTouchModel(data: Data()))
        XCTAssertNil(AdaptiveTouchModel(data: data.prefix(1_727)))
        XCTAssertNil(AdaptiveTouchModel(data: data + Data([0])))
    }
}
