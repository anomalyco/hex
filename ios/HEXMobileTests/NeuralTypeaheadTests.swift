import UIKit
import XCTest
@testable import HEX

/// Labs › Smart context autocorrect in the 3-slot strip: the neural typing model's boundary
/// odds (`TypingLMSnapshot`) fill the next-word slots after a space or a mid-sentence mark,
/// and rerank the completions of a word under way, without a Core ML call per keystroke. Every
/// case here is decided by a fake model's fixed odds, so the tests never need the real one.
@MainActor
final class NeuralTypeaheadTests: XCTestCase {
    private var suiteName: String!
    private var defaults: UserDefaults!
    private var model: TypingDecoderModel!
    private var typingLM: FakeTypeaheadLM!

    override func setUp() async throws {
        suiteName = "NeuralTypeaheadTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
        model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        typingLM = FakeTypeaheadLM()
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    /// A keyboard on `text`, with the English typing model and the fake neural model ready.
    private func makeEngine(_ text: String = "") -> (FixtureTextTarget, FullKeyboardEngine) {
        let target = FixtureTextTarget(text: text)
        target.autocapitalizationType = .none
        target.autocorrectionType = .default
        let autocorrect = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: defaults))
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: autocorrect)
        engine.width = 393
        engine.clock = { 100 }
        engine.configureForField()
        engine.letterOdds = model
        engine.autocorrect.typingLM = typingLM
        engine.autocorrect.typingLMReadsField = true
        engine.refreshSuggestions()
        return (target, engine)
    }

    /// The typing model's own completions at any prefix length: a neutral snapshot (no odds
    /// for any word) asks for its order, which alone stops at six letters.
    private func typingCompletions(_ prefix: String, after previous: String? = nil) -> [String] {
        let neutral = TypingLMSnapshot(contextKey: "I") { _, _ in nil }
        return model.completions(of: prefix, after: previous, allowing: { _ in true }, neural: neutral)
    }

    /// The strip's words for `before`, as the keys show them at that boundary.
    private func words(_ before: String, capitalized: Bool = false, keys: FullKeyboardEngine) -> [String] {
        keys.autocorrect.suggestions(
            beforeInput: before, field: .text, autocorrectionType: .default,
            predictionModel: model, capitalizesNext: capitalized
        ).map(\.replacement)
    }

    // MARK: - Word zero

    func testEmptyFieldAndNewLineStayWithSentenceStarters() {
        // The model answers for an empty key too, which the strip must never read: a causal
        // model has nothing before a text's first word.
        typingLM.words[""] = [.init(text: "neural", logProb: 0)]
        typingLM.logProbs[""] = ["neural": 0]
        let (_, keys) = makeEngine()
        XCTAssertEqual(words("", capitalized: true, keys: keys), ["I", "The", "I'm"])
        XCTAssertEqual(words("Hi\n", capitalized: true, keys: keys), ["I", "The", "I'm"])
        XCTAssertFalse(words("", capitalized: true, keys: keys).contains("neural"))
    }

    // MARK: - Next words

    func testNextWordsAfterSpaceUseWholeNeuralWordsFilteredAndDeduped() {
        typingLM.words["we should"] = [
            .init(text: "go", logProb: -0.2),
            .init(text: "ing", logProb: -0.3),
            .init(text: "shit", logProb: -0.4),
            .init(text: "Go", logProb: -0.5),
            .init(text: "zzqxw", logProb: -0.6),
        ]
        // "ing" and "zzqxw" have no single-token whole-word odds; "shit" is never offered.
        typingLM.logProbs["we should"] = ["go": -0.5, "shit": -0.4]
        let (_, keys) = makeEngine()
        let out = words("we should ", keys: keys)
        XCTAssertEqual(out.first, "go", "\(out)")
        XCTAssertEqual(out.filter { $0.lowercased() == "go" }.count, 1, "\(out)")
        XCTAssertFalse(out.contains { ["ing", "shit", "zzqxw"].contains($0.lowercased()) }, "\(out)")
        XCTAssertEqual(out.count, 3, "\(out)")
    }

    func testCommaSpaceUsesNeuralWordsAndNilFallsBackToClauseStarters() {
        let (_, keys) = makeEngine()
        XCTAssertEqual(words("Running late, ", keys: keys), ["I", "but", "and"])
        typingLM.words["Running late,"] = [
            .init(text: "we", logProb: 0),
            .init(text: "the", logProb: -1),
        ]
        typingLM.logProbs["Running late,"] = ["we": 0, "the": -1]
        XCTAssertEqual(Array(words("Running late, ", keys: keys).prefix(2)), ["we", "the"])
    }

    // MARK: - Completions

    func testLongPrefixesAreCompletedAndRerankedByTheSnapshot() {
        let base = typingCompletions("univers")
        XCTAssertGreaterThanOrEqual(base.count, 2, "\(base)")
        let favorite = base[1]
        let snapshot = TypingLMSnapshot(contextKey: "I", topWords: [.init(text: favorite, logProb: 0)]) { word, _ in
            word.lowercased() == favorite.lowercased() ? 0 : -25
        }
        let ranked = model.completions(of: "univers", after: nil, allowing: { _ in true }, neural: snapshot)
        XCTAssertEqual(ranked.first, favorite, "\(ranked)")
        XCTAssertTrue(ranked.allSatisfy { $0.lowercased().hasPrefix("univers") }, "\(ranked)")
    }

    func testCompletionsTheModelWritesAsSeveralTokensStillFillTheSlots() {
        let base = model.completions(of: "recom", after: nil, allowing: { _ in true })
        XCTAssertGreaterThanOrEqual(base.count, 2, "\(base)")
        // Every candidate is several tokens to the neural model, so none has odds to blend.
        let snapshot = TypingLMSnapshot(contextKey: "I") { _, _ in nil }
        let ranked = model.completions(of: "recom", after: nil, allowing: { _ in true }, neural: snapshot)
        XCTAssertEqual(ranked, base, "the typing model's own order fills both slots")
    }

    func testCompletionsNeverOfferMoreThanTwoSlots() {
        let allScored = TypingLMSnapshot(contextKey: "I") { _, _ in 0 }
        let ranked = model.completions(of: "pass", after: "we", allowing: { _ in true }, neural: allScored)
        XCTAssertLessThanOrEqual(ranked.count, 2, "\(ranked)")
    }

    func testDirectCompletionsKeepTheSixLetterCapWithoutANeuralModel() {
        XCTAssertTrue(model.completions(of: "1234567", after: nil, allowing: { _ in true }).isEmpty)
        XCTAssertTrue(model.completions(of: "1234567", after: nil, allowing: { _ in true }, neural: nil).isEmpty)
    }

    func testNeuralNextWordsSpeakThePronounInItsOwnCase() {
        typingLM.words["i think"] = [.init(text: "i", logProb: 0), .init(text: "i'm", logProb: -0.1)]
        typingLM.logProbs["i think"] = ["i": 0, "i'm": -0.1]
        let (_, keys) = makeEngine()
        let out = words("i think ", keys: keys)
        XCTAssertTrue(out.contains("I"), "\(out)")
        XCTAssertTrue(out.contains("I'm"), "\(out)")
    }

    func testMidWordPrefixUsesTheBoundarySnapshot() throws {
        let base = model.completions(of: "pass", after: "we", allowing: { _ in true })
        XCTAssertGreaterThanOrEqual(base.count, 2, "\(base)")
        let favorite = base[1]
        typingLM.words["we"] = [.init(text: favorite, logProb: 0)]
        typingLM.logProbs["we"] = [favorite.lowercased(): 0]
        let (_, keys) = makeEngine()
        let out = words("we pass", keys: keys)
        XCTAssertTrue(out.contains(favorite), "\(out)")
    }

    func testSevenLetterPrefixCompletesOnlyOnceTheSnapshotIsReady() throws {
        let base = typingCompletions("understand", after: "we")
        // The typing model's second choice, which the dictionary alone does not put first.
        let favorite = try XCTUnwrap(base.last)
        typingLM.words["we"] = [.init(text: favorite, logProb: 0)]
        typingLM.logProbs["we"] = [favorite.lowercased(): 0]
        let (_, keys) = makeEngine()
        let withNeural = words("we understand", keys: keys)
        XCTAssertEqual(withNeural.dropFirst().first, favorite, "\(withNeural)")
        keys.autocorrect.typingLM = nil
        XCTAssertNotEqual(words("we understand", keys: keys).dropFirst().first, favorite)
    }

    // MARK: - Boundary ready

    func testBoundaryReadyRefreshesOnlyAtTheSameCursor() {
        let (_, keys) = makeEngine("we should ")
        let before = keys.suggestions.map(\.replacement)
        typingLM.words["we should"] = [.init(text: "banana", logProb: 0)]
        typingLM.logProbs["we should"] = ["banana": 0]
        XCTAssertFalse(before.contains("banana"), "\(before)")
        keys.neuralBoundaryReady("we can")
        XCTAssertEqual(keys.suggestions.map(\.replacement), before, "the cursor moved: nothing changes")
        keys.neuralBoundaryReady("we should")
        XCTAssertEqual(keys.suggestions.first?.replacement, "banana", "\(keys.suggestions.map(\.replacement))")
    }

    func testBoundaryReadyCallbackInstalledAndFiresTheStrip() async throws {
        let (_, keys) = makeEngine("we should ")
        XCTAssertNotNil(typingLM.observer, "the keys hand the model a place to answer")
        typingLM.words["we should"] = [.init(text: "banana", logProb: 0)]
        typingLM.logProbs["we should"] = ["banana": 0]
        typingLM.fire("we should")
        let deadline = Date().addingTimeInterval(2)
        while keys.suggestions.first?.replacement != "banana", Date() < deadline {
            try await Task.sleep(nanoseconds: 2_000_000)
        }
        XCTAssertEqual(keys.suggestions.first?.replacement, "banana", "\(keys.suggestions.map(\.replacement))")
    }

    // MARK: - Off, unloaded or unready

    func testOffOrUnreadyProducesExactlyTheOldStrip() {
        typingLM.words["hello"] = [.init(text: "banana", logProb: 0)]
        typingLM.logProbs["hello"] = ["banana": 0]
        let (_, keys) = makeEngine()
        let contexts = ["", "hello ", "good ", "Running late, ", "we pass", "we understand"]
        keys.autocorrect.typingLM = nil
        let off = contexts.map { words($0, keys: keys) }
        keys.autocorrect.typingLM = typingLM
        keys.autocorrect.typingLMReadsField = true
        let on = contexts.map { words($0, keys: keys) }
        XCTAssertEqual(on[1].first, "banana", "the model is read when it may be")
        XCTAssertEqual(on[2], off[2], "no snapshot: the same words")
        keys.autocorrect.typingLMReadsField = false
        XCTAssertEqual(contexts.map { words($0, keys: keys) }, off, "the field is not one it may read")
    }

    func testSnapshotWordsAreCappedAndOrdered() {
        let ranked = (0..<10).map { TypingLMSnapshot.Word(text: "w\($0)", logProb: Double(-$0)) }
        let snapshot = TypingLMSnapshot(contextKey: "x", topWords: ranked) { _, _ in nil }
        XCTAssertEqual(snapshot.topWords().map(\.text), ["w0", "w1", "w2"])
        XCTAssertEqual(snapshot.topWords(limit: 4).count, 4)
        XCTAssertTrue(snapshot.topWords(limit: 0).isEmpty)
    }
}

/// A typing model that says what a test tells it to: the words it keeps for a boundary, and
/// their odds, with the callback a keyboard installs.
private final class FakeTypeaheadLM: TypingLMScoring, @unchecked Sendable {
    /// The words each boundary keeps, in odds order (`TypingLMSnapshot.topWords`).
    var words: [String: [TypingLMSnapshot.Word]] = [:]
    /// ln P(word) by boundary key, for the words `words` names.
    var logProbs: [String: [String: Double]] = [:]
    private(set) var prefetched: [String] = []
    private(set) var cleared = 0
    private(set) var observer: (@Sendable (String) -> Void)?

    func prefetchBoundary(leftContext: String) {
        let key = TypingLMContext.key(leftContext)
        if !key.isEmpty, prefetched.last != key { prefetched.append(key) }
    }

    func snapshot(leftContext: String) -> TypingLMSnapshot? {
        let key = TypingLMContext.key(leftContext)
        guard let ranked = words[key] else { return nil }
        let table = logProbs[key] ?? [:]
        return TypingLMSnapshot(contextKey: key, prefetchMS: 1.5, topWords: ranked) { word, _ in
            table[word.lowercased()]
        }
    }

    func scoreClause(
        left: String, candidates: [String], right: String,
        completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
    ) {
        MainActor.assumeIsolated { completion(nil) }
    }

    func setBoundaryObserver(_ observer: (@Sendable (String) -> Void)?) {
        self.observer = observer
    }

    func clearPrefetch() {
        cleared += 1
    }

    func fire(_ key: String) {
        observer?(key)
    }
}
