import QuartzCore
import UIKit
import XCTest
@testable import HEX

/// Deterministic verification for the rebuilt modern `en.hextm`, additive 80 KB `en.valid`
/// mmap sidecar, archaic-trap eviction, and 608 B `en.hxkg` per-key 2D Gaussian table.
@MainActor
final class ModernVocabularyAndGaussiansTests: XCTestCase {
    private var savedMajorVersion = 0

    override func setUp() async throws {
        savedMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = savedMajorVersion
    }

    func testModernVocabularyBundledModelAndAdditiveValidSidecar() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let validList = try XCTUnwrap(HexWordList.bundled("en", "valid"))

        XCTAssertEqual(model.wordCount, 100_357)
        XCTAssertLessThanOrEqual(model.byteCount, 3_600_000)
        XCTAssertEqual(validList.byteCount, 81_913)
        XCTAssertNil(HexWordList.bundled("en", "capitals"))

        let modernWords = [
            "opencode", "worktree", "worktrees", "clippy", "kubectl", "jsonl", "ndjson", "lgtm",
            "ci", "pr", "prs", "subagent", "subagents", "onnx", "gguf", "coreml", "pytest",
            "ruff", "vitest", "rustc", "cargo", "wgsl", "tailscale", "cloudflare", "wrangler",
            "sqlite", "duckdb", "parquet", "tokenizer", "logits", "prosody", "disfluency",
        ]
        for word in modernWords {
            XCTAssertNotNil(model.index(of: word), "en.hextm must include modern term \(word)")
            XCTAssertFalse(validList.contains(word), "en.valid must stay disjoint from en.hextm on \(word)")
        }

        let modernPairs: [(String, String)] = [
            ("cargo", "clippy"), ("git", "worktree"), ("merge", "pr"), ("green", "ci"),
            ("looks", "lgtm"), ("kubectl", "get"), ("with", "opencode"), ("in", "jsonl"),
        ]
        for (first, second) in modernPairs {
            XCTAssertTrue(model.hasPair(first, second), "en.hextm must include modern bigram \(first) \(second)")
        }

        let archaicWords = [
            "thou", "unto", "hath", "thee", "thy", "thine", "doth", "dost", "shalt", "wast",
            "wert", "hast", "saith", "spake", "begat", "whence", "whither", "thence", "hither",
            "thither", "wherefore", "betwixt", "verily", "forsooth", "methinks", "prithee", "quoth",
        ]
        for archaic in archaicWords {
            XCTAssertNil(model.index(of: archaic), "archaic word \(archaic) must be evicted from en.hextm")
            XCTAssertFalse(validList.contains(archaic), "archaic word \(archaic) must not leak into en.valid")
        }

        let checker = SystemTextChecker(language: "en_US")
        checker.warmUp()
        let suite = "ModernValid-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let ac = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        ac.decoder = TypingDecoder(model: model)

        for word in ["opencode", "worktree", "clippy", "kubectl", "jsonl", "lgtm", "orchards", "coyotes"] {
            XCTAssertTrue(checker.isWordValid(word), "\(word) must validate as a known lowercase word")
        }
        XCTAssertFalse(checker.isWordValid("qzxjvkq"))
        XCTAssertFalse(checker.isWordValid("monday"), "English proper nouns still rely on UITextChecker capitals")
        XCTAssertTrue(checker.isWordValid("Monday"))
    }

    func testModernDevAndChatWordsTapAndSwipeCleanly() throws {
        let suite = "ModernTapSwipe-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let target = FixtureTextTarget()
        target.autocapitalizationType = UITextAutocapitalizationType.none
        let checker = SystemTextChecker(language: "en_US")
        checker.warmUp()
        let ac = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        ac.contextModel = model
        ac.decoder = TypingDecoder(model: model)
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
        engine.width = 402
        engine.letterOdds = model
        var now: TimeInterval = 500
        engine.clock = { now }
        engine.configureForField()

        func tap(_ point: CGPoint) {
            engine.touchBegan(id: 1, at: point)
            engine.touchEnded(id: 1, at: point)
            now += 0.1
        }
        let space = try XCTUnwrap(engine.layout.key(.space)).frame
        let spacePt = CGPoint(x: space.midX, y: space.midY)

        // 1. Clean tapping of modern engineering/Slack terms never false-corrects or splits.
        let cleanTapWords = [
            "opencode", "worktree", "worktrees", "clippy", "kubectl", "jsonl", "ndjson",
            "lgtm", "pr", "ci", "subagent", "onnx", "gguf", "pytest", "wrangler", "backpressure",
        ]
        for word in cleanTapWords {
            while target.hasText { target.deleteBackward() }
            target.insertText("check ")
            engine.textDidChange()
            let baseLen = target.text.count
            for ch in word {
                let f = try XCTUnwrap(engine.layout.key(.character(String(ch)))).frame
                tap(CGPoint(x: f.midX, y: f.midY))
            }
            tap(spacePt)
            let got = target.text.dropFirst(baseLen).trimmingCharacters(in: .whitespaces)
            XCTAssertEqual(got, word, "clean tap of \(word) must stay untouched, got \(got)")
        }

        // 2. Proper-noun capitalisation in English ("mary " -> "Mary ") stays intact with en.valid loaded.
        while target.hasText { target.deleteBackward() }
        target.autocapitalizationType = .sentences
        target.insertText("Ask ")
        engine.configureForField()
        for ch in "mary" {
            let f = try XCTUnwrap(engine.layout.key(.character(String(ch)))).frame
            tap(CGPoint(x: f.midX, y: f.midY))
        }
        tap(spacePt)
        XCTAssertEqual(target.text, "Ask Mary ")

        // 3. Swiping modern dev/chat words in context resolves Top-1 cleanly.
        let swipe = SwipeTyping(engine: engine, model: model)
        let swipePhrases: [(prev: String, word: String)] = [
            ("cargo", "clippy"),
            ("git", "worktree"),
            ("looks", "lgtm"),
            ("merge", "pr"),
            ("green", "ci"),
            ("run", "kubectl"),
            ("in", "jsonl"),
            ("with", "opencode"),
            ("export", "onnx"),
            ("spawn", "subagent"),
        ]
        let keys = engine.swipeKeys
        for item in swipePhrases {
            let pts = SwipePath.through(item.word, keys: keys)
            let ts = (0..<pts.count).map { Double($0) * 0.010 }
            let got = swipe.decoder.decode(pts, times: ts, keys: keys, previous: item.prev, limit: 3).map { $0.text.lowercased() }
            XCTAssertEqual(got.first, item.word, "swipe '\(item.prev) \(item.word)' got \(got)")
        }
    }

    func testArchaicWordsNeverHijackModernSwipesOrTaps() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        var decoder = SwipeDecoder(model: model)
        decoder.neverSuggest = TypingDecoder.NeverSuggest(
            OffensiveWords.bundled("en").blocked(allowSwearing: false), model: model
        )
        var extra = SwipeDecoder.ExtraWords()
        extra.add(AutocorrectEngine.englishContractions, cost: { SwipeDecoder.costOfContraction($0) }, model: model, contractions: true)
        decoder.extraWords = extra
        let layout = KeyboardLayout(width: 402, language: .english)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))

        let pairs: [(modern: String, archaic: String, prev: String)] = [
            ("you", "thou", "thank"),
            ("into", "unto", "went"),
            ("have", "hath", "he"),
            ("three", "thee", "with"),
            ("they", "thy", "all"),
            ("shall", "shalt", "we"),
            ("does", "doth", "it"),
            ("has", "hast", "she"),
            ("said", "saith", "he"),
            ("spoke", "spake", "they"),
        ]
        func sampleUniform(_ pts: [CGPoint], count: Int) -> [CGPoint] {
            guard pts.count >= 2, count >= 2 else { return pts }
            return (0..<count).map { idx in
                let u = Double(idx) / Double(count - 1) * Double(pts.count - 1)
                let lo = min(pts.count - 2, Int(u))
                let frac = CGFloat(u - Double(lo))
                return CGPoint(
                    x: pts[lo].x + frac * (pts[lo + 1].x - pts[lo].x),
                    y: pts[lo].y + frac * (pts[lo + 1].y - pts[lo].y)
                )
            }
        }

        for pair in pairs {
            let mPts = sampleUniform(SwipePath.through(pair.modern, keys: keys), count: 32)
            let aPts = sampleUniform(SwipePath.through(pair.archaic, keys: keys), count: 32)
            let blended = (0..<32).map { i in
                CGPoint(
                    x: 0.78 * mPts[i].x + 0.22 * aPts[i].x,
                    y: 0.78 * mPts[i].y + 0.22 * aPts[i].y
                )
            }
            let ts = (0..<32).map { Double($0) * 0.012 }
            let readings = decoder.decode(blended, times: ts, keys: keys, previous: pair.prev, limit: 4).map { $0.text.lowercased() }
            XCTAssertFalse(readings.contains(pair.archaic), "archaic \(pair.archaic) leaked into \(readings)")
            XCTAssertTrue(readings.prefix(3).contains(pair.modern), "expected \(pair.modern) in top-3 of \(readings)")
        }
    }

    func testBundledPerKeyGaussiansAndLayoutGuard() throws {
        let gaussians = try XCTUnwrap(SwipeDecoder.KeyGaussians.bundled("en"))
        XCTAssertEqual(gaussians.byteCount, 608)

        let q = try XCTUnwrap(gaussians.entry(for: "q"))
        let p = try XCTUnwrap(gaussians.entry(for: "p"))
        let a = try XCTUnwrap(gaussians.entry(for: "a"))
        let l = try XCTUnwrap(gaussians.entry(for: "l"))
        XCTAssertGreaterThan(q.muX, 0.15, "left-edge q shifts inward toward w")
        XCTAssertLessThan(p.muX, -0.10, "right-edge p shifts inward toward o")
        XCTAssertGreaterThan(a.muX, 0.05)
        XCTAssertLessThan(l.muX, -0.05)

        for scalar in UInt8(ascii: "a")...UInt8(ascii: "z") {
            let ch = Character(UnicodeScalar(scalar))
            let g = try XCTUnwrap(gaussians.entry(for: ch), "missing key gaussian for \(ch)")
            XCTAssertTrue((0.14...0.45).contains(g.sigmaX), "\(ch) sigmaX=\(g.sigmaX)")
            XCTAssertTrue((0.14...0.45).contains(g.sigmaY), "\(ch) sigmaY=\(g.sigmaY)")
            XCTAssertLessThanOrEqual(abs(g.rho), 0.75)
        }

        let qwertyKeys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402, language: .english)))
        let dvorakKeys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402, language: .english, letters: .dvorak)))
        let frenchKeys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402, language: .french)))
        XCTAssertTrue(SwipeDecoder.isStandardQwerty(qwertyKeys))
        XCTAssertFalse(SwipeDecoder.isStandardQwerty(dvorakKeys))
        XCTAssertFalse(SwipeDecoder.isStandardQwerty(frenchKeys))
    }
}
