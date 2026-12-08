import UIKit
import XCTest
@testable import HEX

@MainActor
final class MobileTypingPolicyTests: XCTestCase {
    private final class Checker: TextChecking {
        func isWordValid(_ word: String) -> Bool { ["hello", "the", "world"].contains(word.lowercased()) }
        func guesses(for word: String) -> [String] { [] }
        func completions(for prefix: String) -> [String] { [] }
    }

    private func autocorrect(defaults: UserDefaults? = nil) -> AutocorrectEngine {
        AutocorrectEngine(checker: Checker(), learnedWords: LearnedWordsStore(defaults: defaults))
    }

    func testFirstExplicitKeepSurvivesFreshEngineAndLegacyJSON() throws {
        let name = "OneShotKeep-" + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        // Existing installations use a bare JSON string array; no migration is required.
        defaults.set(try JSONEncoder().encode(["quorv"]), forKey: LearnedWordsStore.defaultsKey)
        let first = autocorrect(defaults: defaults)
        XCTAssertEqual(first.replacementOnSpace(beforeInput: "teh", field: .text, autocorrectionType: .default)?.replacement, "the")
        first.suppressAndKeep("teh")
        let fresh = autocorrect(defaults: defaults)
        XCTAssertTrue(fresh.learnedWords.contains("quorv"))
        XCTAssertTrue(fresh.learnedWords.contains("teh"))
        XCTAssertNil(fresh.replacementOnSpace(beforeInput: "teh", field: .text, autocorrectionType: .default))
    }

    func testFirstQuotedKeepAndImmediateRevertBothPersistWithAsyncStrip() throws {
        for revert in [false, true] {
            let name = "AsyncKeep-" + UUID().uuidString
            let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
            defer { defaults.removePersistentDomain(forName: name) }
            let target = FixtureTextTarget()
            target.autocapitalizationType = UITextAutocapitalizationType.none
            let corrector = autocorrect(defaults: defaults)
            corrector.decoder = TypingDecoder(model: try XCTUnwrap(TypingDecoderModel.bundled("en")))
            let engine = FullKeyboardEngine(target: target, autocorrect: corrector)
            var time = 100.0
            engine.clock = { time }
            engine.configureForField()
            func tap(_ kind: KeyKind) throws {
                let frame = try XCTUnwrap(engine.layout.key(kind)).frame
                let point = CGPoint(x: frame.midX, y: frame.midY)
                engine.touchBegan(id: 1, at: point)
                engine.touchEnded(id: 1, at: point)
                time += 0.1
            }
            for letter in "teh" { try tap(.character(String(letter))) }
            if revert {
                try tap(.space)
                XCTAssertEqual(target.text, "the ")
                try tap(.delete)
                XCTAssertEqual(engine.suggestions.first?.kind, .revert)
            } else {
                XCTAssertEqual(engine.suggestions.first?.kind, .keepLiteral)
            }
            engine.acceptSuggestion(try XCTUnwrap(engine.suggestions.first))
            let fresh = autocorrect(defaults: defaults)
            XCTAssertTrue(fresh.learnedWords.contains("teh"))
            XCTAssertNil(fresh.replacementOnSpace(beforeInput: "teh", field: .text, autocorrectionType: .default))
        }
    }
    func testKeptWordsLoadTenThousandUsingExistingJSONFormat() throws {
        let name = "KeepCap-" + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let words = (0..<10_001).map { "keptword\($0)" }
        defaults.set(try JSONEncoder().encode(words), forKey: LearnedWordsStore.defaultsKey)
        let store = LearnedWordsStore(defaults: defaults)
        XCTAssertEqual(store.words.count, 10_000)
        XCTAssertFalse(store.contains(words[0]))
        XCTAssertTrue(store.contains(words[10_000]))
        store.recordExplicitKeep("anotherword")
        XCTAssertEqual(LearnedWordsStore(defaults: defaults).words.count, 10_000)
        XCTAssertTrue(LearnedWordsStore(defaults: defaults).contains("anotherword"))
    }

    func testLearnedWordsByteBudgetKeepsNewestSuffixWithJSONEscapes() throws {
        XCTAssertEqual(LearnedWordsStore.maxBytes, 256 * 1024)
        let name = "KeepBytes-" + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let words = (0..<10_000).map { "keptword\($0)" }
        defaults.set(try JSONEncoder().encode(words), forKey: LearnedWordsStore.defaultsKey)
        let store = LearnedWordsStore(defaults: defaults)
        // A large imported word forces thousands of evictions in one save. UTF-8 and JSON
        // escaping must both count, without encoding the remaining array per eviction.
        let newest = String(repeating: "é\"\\/\u{0001}", count: 12_000)
        store.learn(newest)
        let data = try XCTUnwrap(defaults.data(forKey: LearnedWordsStore.defaultsKey))
        XCTAssertLessThanOrEqual(data.count, 256 * 1024)
        XCTAssertLessThan(store.words.count, 9_000)
        XCTAssertGreaterThan(store.words.count, 1)
        XCTAssertEqual(store.words.last, newest)
        XCTAssertEqual(Array(store.words.dropLast()), Array(words.suffix(store.words.count - 1)))
        XCTAssertFalse(store.contains(words[0]))
        XCTAssertEqual(LearnedWordsStore(defaults: defaults).words, store.words)
        store.learn(String(repeating: "x", count: LearnedWordsStore.maxBytes))
        XCTAssertTrue(store.words.isEmpty)
        XCTAssertEqual(defaults.data(forKey: LearnedWordsStore.defaultsKey), Data("[]".utf8))
    }

    func testNewModelOffensiveWordsStayBlockedUnlessSwearingIsAllowed() throws {
        for (language, slur, swear) in [("fr", "pédé", "merde"), ("it", "frocio", "cazzo"), ("pt", "viado", "porra")] {
            let model = try XCTUnwrap(TypingDecoderModel.bundled(language))
            let words = OffensiveWords.bundled(language)
            for word in [slur, swear] {
                XCTAssertNotNil(model.index(of: word), "\(language): \(word) must exercise a bundled model word")
                XCTAssertTrue(words.blocks(word, allowSwearing: false))
            }
            XCTAssertEqual(words.kind(of: slur), .slur)
            XCTAssertEqual(words.kind(of: swear), .swear)
            XCTAssertTrue(words.blocks(slur.uppercased(), allowSwearing: true))
            XCTAssertFalse(words.blocks(swear, allowSwearing: true))
        }
    }

    func testLanguageModelChangeDiscardsQueuedCompletionAndContinuationMass() async throws {
        let english = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let italian = try XCTUnwrap(TypingDecoderModel.bundled("it"))
        // Also cover the empty-completions snapshot queued before letterOdds is installed.
        for oldModel in [italian, nil] as [TypingDecoderModel?] {
            let target = FixtureTextTarget(text: "ca")
            target.autocapitalizationType = UITextAutocapitalizationType.none
            let corrector = autocorrect()
            corrector.decoder = TypingDecoder(model: italian)
            let engine = FullKeyboardEngine(target: target, autocorrect: corrector)
            engine.letterOdds = oldModel
            engine.refreshSuggestions()
            // Finish the serial search while holding the main actor. Its completion is now
            // queued, but cannot run until after we change the model below.
            engine.suggestionWorker.queue.sync {}
            if let oldModel {
                XCTAssertNotNil(oldModel.continuations(after: try XCTUnwrap(oldModel.encode("ca"))))
            }
            let pending = engine.suggestions
            engine.letterOdds = english
            let stale = expectation(description: "old language must not publish")
            stale.isInverted = true
            engine.onChange = { stale.fulfill() }
            await fulfillment(of: [stale], timeout: 0.1)
            XCTAssertEqual(engine.suggestions, pending)
            XCTAssertNil(engine.continuationMass(oldModel ?? english))

            let fresh = expectation(description: "new language publishes")
            engine.onChange = { fresh.fulfill() }
            engine.refreshSuggestions()
            await fulfillment(of: [fresh], timeout: 5)
            XCTAssertNotNil(engine.continuationMass(english))
            XCTAssertGreaterThan(engine.suggestions.count, 1, "stale empty completions must not mask the new model")
        }
    }

    func testValidityListsSurviveDisablingSpatialDecoder() throws {
        for language in [KeyboardLanguage.french, .polish, .italian, .portuguese, .norwegian] {
            let checker = SystemTextChecker()
            let engine = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: nil))
            engine.setLanguage(language, available: [])
            let model = try XCTUnwrap(TypingDecoderModel.bundled(language.rawValue))
            engine.decoder = TypingDecoder(model: model)
            engine.decoder = nil
            XCTAssertEqual(checker.ownWords?.language, language.rawValue)
            XCTAssertTrue(engine.hasWords)
            XCTAssertFalse(checker.isWordValid("qzxjvkq"))
        }
    }

    func testGermanPitchAndSharpSSwipe() throws {
        let saved = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
        defer { KeyboardLanguage.systemMajorVersion = saved }
        let layout = KeyboardLayout(width: 390, language: .german)
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: layout))
        let q = try XCTUnwrap(keys.centres["q"]), w = try XCTUnwrap(keys.centres["w"])
        XCTAssertEqual(keys.pitch.width, w.x - q.x, accuracy: 0.01)
        XCTAssertEqual(keys.pitch.width, 34.818, accuracy: 0.1)
        XCTAssertEqual(layout.swipePitch, keys.pitch.width, accuracy: 0.01)
        let model = try XCTUnwrap(TypingDecoderModel.bundled("de"))
        let grid = SwipeDecoder.KeyGrid(
            keys, model: model, pitch: SwipeDecoder.Vec(x: Double(keys.pitch.width), y: Double(keys.pitch.height)),
            gaussians: nil, centroidScale: 0
        )
        XCTAssertEqual(grid.keyOfCode[Int(try XCTUnwrap(model.codes["ß"]))], grid.keyOfCode[Int(try XCTUnwrap(model.codes["s"]))])
        let decoder = SwipeDecoder(model: model)
        for word in ["straße", "groß", "heiß"] {
            let path = SwipePath.through(word.replacingOccurrences(of: "ß", with: "s"), keys: keys)
            let readings = decoder.decode(path, keys: keys, limit: 4).map(\.text)
            XCTAssertTrue(readings.contains(word), "\(word): \(readings)")
        }
    }

    func testGaussianFallbackKeepsNatScaleAndUsesAnisotropy() throws {
        let p = TypingDecoder.Parameters()
        let fallback = SwipeDecoder.KeyGaussian(sigmaX: p.sigmaX, sigmaY: p.sigmaY)
        XCTAssertEqual(TypingDecoder.gaussianCost(dx: p.sigmaX, dy: p.sigmaY, gaussian: fallback, parameters: p), 1, accuracy: 1e-12)
        let anisotropic = SwipeDecoder.KeyGaussian(muX: 0.1, muY: -0.1, sigmaX: 0.4, sigmaY: 0.15, rho: 0.3)
        let center = TypingDecoder.gaussianCost(dx: 0.1, dy: -0.1, gaussian: anisotropic, parameters: p)
        let horizontal = TypingDecoder.gaussianCost(dx: 0.3, dy: -0.1, gaussian: anisotropic, parameters: p)
        let vertical = TypingDecoder.gaussianCost(dx: 0.1, dy: 0.1, gaussian: anisotropic, parameters: p)
        XCTAssertGreaterThan(vertical - center, horizontal - center)
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 393)))
        let taps = [try XCTUnwrap(keys.centres["e"])]
        let isotropic = try XCTUnwrap(TypingDecoder.tapCostMatrix(taps: taps, model: model, keys: keys, parameters: p))
        let table = try XCTUnwrap(SwipeDecoder.KeyGaussians.bundled("en"))
        let calibrated = try XCTUnwrap(TypingDecoder.tapCostMatrix(taps: taps, model: model, keys: keys, parameters: p, gaussians: table))
        XCTAssertNotEqual(isotropic, calibrated)
        XCTAssertEqual(calibrated[0][Int(try XCTUnwrap(model.codes["e"]))], 0, accuracy: 1e-12)
        // A non-QWERTY layout must never inherit English thumb calibration.
        let german = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 393, language: .german)))
        XCTAssertEqual(
            TypingDecoder.tapCostMatrix(taps: taps, model: model, keys: german, parameters: p, gaussians: table),
            TypingDecoder.tapCostMatrix(taps: taps, model: model, keys: german, parameters: p)
        )
    }

    func testWorkerDiscardsRunningAndQueuedStaleResults() async {
        let worker = SuggestionWorker()
        let started = expectation(description: "old search started")
        let latest = expectation(description: "latest search published")
        let release = DispatchSemaphore(value: 0)
        var published: [Int] = []
        worker.submit({
            XCTAssertFalse(Thread.isMainThread)
            started.fulfill()
            release.wait()
            return 1
        }, completion: { published.append($0) })
        await fulfillment(of: [started], timeout: 5)
        worker.submit({ 2 }, completion: { published.append($0) })
        worker.submit({ 3 }, completion: { value in
            published.append(value)
            latest.fulfill()
        })
        release.signal()
        await fulfillment(of: [latest], timeout: 5)
        XCTAssertEqual(published, [3])
    }

    func testRapidLettersAndSpaceMatchSynchronousCommitWhileStripIsBusy() async throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        func make(_ execution: SuggestionWorker.Execution) -> (FullKeyboardEngine, FixtureTextTarget) {
            let target = FixtureTextTarget()
            target.autocapitalizationType = UITextAutocapitalizationType.none
            let corrector = autocorrect()
            corrector.decoder = TypingDecoder(model: model)
            let engine = FullKeyboardEngine(suggestionExecution: execution, target: target, autocorrect: corrector)
            engine.width = 393
            engine.configureForField()
            return (engine, target)
        }
        let (background, actual) = make(.background)
        let (immediate, expected) = make(.immediate)
        let started = expectation(description: "strip busy")
        let released = DispatchSemaphore(value: 0)
        background.suggestionWorker.submit({
            started.fulfill()
            released.wait()
            return 0
        }, completion: { _ in XCTFail("stale strip work published") })
        await fulfillment(of: [started], timeout: 5)
        defer { released.signal() }
        var now = 100.0
        var letterMicros: [Double] = []
        for character in String(repeating: "hellp teh world ", count: 10) {
            for engine in [background, immediate] {
                engine.clock = { now }
                let kind: KeyKind = character == " " ? .space : .character(String(character))
                let frame = try XCTUnwrap(engine.layout.key(kind)).frame
                let point = CGPoint(x: frame.midX, y: frame.midY)
                engine.touchBegan(id: 1, at: point)
                let started = DispatchTime.now().uptimeNanoseconds
                engine.touchEnded(id: 1, at: point)
                if engine === background, character != " " {
                    letterMicros.append(Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000)
                }
            }
            now += 0.08
        }
        let sorted = letterMicros.sorted()
        let p95 = sorted[Int(Double(sorted.count - 1) * 0.95)]
        print("Async strip main-actor touchEnded: \(sorted.count) letters, p95 \(p95) µs")
        XCTAssertLessThan(p95, 1_000, "lexical search must not block the main actor")
        XCTAssertEqual(actual.text, expected.text)
        XCTAssertTrue(actual.text.contains("the "))
        XCTAssertEqual(background.suggestions, immediate.suggestions, "Space publishes current next-word predictions, not old lexical readings")
    }

    func testUnknownTwoLetterTokenRequiresTwoExplicitKeepsAcrossSessions() throws {
        let name = "TwoLetterKeep-" + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        func makeEngine(context: String = "that ") -> (FixtureTextTarget, FullKeyboardEngine) {
            let target = FixtureTextTarget(text: context)
            target.autocapitalizationType = .sentences
            let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
            ac.contextModel = model
            ac.decoder = TypingDecoder(model: model)
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
            engine.width = 402
            engine.letterOdds = model
            var now = 1_000.0
            engine.clock = { now += 0.1; return now }
            engine.configureForField()
            return (target, engine)
        }
        func typeLowJs(_ engine: FullKeyboardEngine) throws {
            let jHit = try XCTUnwrap(engine.layout.key(.character("j"))).hitFrame
            let lowI = CGPoint(x: jHit.minX + 0.5 * jHit.width, y: jHit.minY + 20)
            let s = try XCTUnwrap(engine.layout.key(.character("s"))).frame
            let sp = try XCTUnwrap(engine.layout.key(.space)).frame
            for pt in [lowI, CGPoint(x: s.midX, y: s.midY), CGPoint(x: sp.midX, y: sp.midY)] {
                engine.touchBegan(id: 1, at: pt)
                engine.touchEnded(id: 1, at: pt)
            }
        }

        // Session 1: revert "is" -> "js" once; pending keeps == 1, not yet learned.
        let (t1, e1) = makeEngine()
        try typeLowJs(e1)
        XCTAssertEqual(t1.text, "that is ")
        e1.deleteBackward()
        let revert1 = try XCTUnwrap(e1.suggestions.first { $0.kind == .revert })
        e1.acceptSuggestion(revert1)
        XCTAssertEqual(t1.text, "that js")
        XCTAssertFalse(LearnedWordsStore(defaults: defaults).contains("js"))
        XCTAssertEqual(LearnedWordsStore(defaults: defaults).pendingCounts(for: "js")?.keeps, 1)

        // Session 2: fresh engine still corrects "that js" -> "that is"; second keep persists it.
        let (t2, e2) = makeEngine()
        try typeLowJs(e2)
        XCTAssertEqual(t2.text, "that is ")
        e2.deleteBackward()
        let revert2 = try XCTUnwrap(e2.suggestions.first { $0.kind == .revert })
        e2.acceptSuggestion(revert2)
        XCTAssertTrue(LearnedWordsStore(defaults: defaults).contains("js"))
        XCTAssertNil(LearnedWordsStore(defaults: defaults).pendingCounts(for: "js"))

        // Session 3: once learned after two keeps, "that js" stays literal.
        let (t3, e3) = makeEngine()
        try typeLowJs(e3)
        XCTAssertEqual(t3.text, "that js ")

        // Known two-letter words and 3+ letter words still persist on the first keep.
        let (_, e4) = makeEngine()
        e4.autocorrect.suppressAndKeep("jo")
        e4.autocorrect.suppressAndKeep("id")
        e4.autocorrect.suppressAndKeep("teh")
        let store = LearnedWordsStore(defaults: defaults)
        XCTAssertTrue(store.contains("jo"))
        XCTAssertTrue(store.contains("id"))
        XCTAssertTrue(store.contains("teh"))

        // Legacy Pending JSON without `keeps` still decodes cleanly.
        let legacy = Data(#"{"moonquill":{"sessions":2,"day":20795}}"#.utf8)
        let decoded = try JSONDecoder().decode([String: LearnedWordsStore.Pending].self, from: legacy)
        XCTAssertEqual(decoded["moonquill"], LearnedWordsStore.Pending(sessions: 2, keeps: 0, day: 20795))

        // TypingLearning.derive requires two rejections for 2-letter tokens, one for 3+.
        let derived1 = TypingLearning.derive(from: [
            TypingJournalCorrection(kind: .undone, typed: "is", final: "js", at: 1),
            TypingJournalCorrection(kind: .undone, typed: "the", final: "teh", at: 2),
        ])
        XCTAssertFalse(derived1.rejected.contains("js"))
        XCTAssertTrue(derived1.rejected.contains("teh"))
        let derived2 = TypingLearning.derive(from: [
            TypingJournalCorrection(kind: .undone, typed: "is", final: "js", at: 1),
            TypingJournalCorrection(kind: .keptTyped, typed: "is", final: "js", at: 2),
        ])
        XCTAssertTrue(derived2.rejected.contains("js"))
    }
}
