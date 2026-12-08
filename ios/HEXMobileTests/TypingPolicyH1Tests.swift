import UIKit
import XCTest
@testable import HEX

@MainActor
final class TypingPolicyH1Tests: XCTestCase {
    private func corrector() throws -> AutocorrectEngine {
        let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: nil))
        ac.decoder = TypingDecoder(model: try XCTUnwrap(TypingDecoderModel.bundled("en")))
        ac.decoderKeys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402)))
        return ac
    }

    private func replacement(_ text: String, _ ac: AutocorrectEngine, centered: Bool = false) -> String? {
        let token = AutocorrectEngine.currentToken(in: text) ?? ""
        ac.decoderTaps = centered ? token.lowercased().compactMap { ac.decoderKeys?.centres[$0] } : nil
        return ac.replacementOnSpace(beforeInput: text, field: .text, autocorrectionType: .default)?.replacement
    }

    func testStructuralTokensStayLiteral() throws {
        let ac = try corrector()
        for token in ["https://example.org/auth", "example.org?name=thwir", "user@example.org", "@thwir", "#thwir", "snake_thwir",
                      "--thwir", "v3", "p9thwir", "node.thwir", "obj->thwir", "Type::thwir",
                      "C:\\thwir", "`thwir", "`code thwir", "ALL_CAPS", "HTTP", "JSON",
                      "getUserId", "fetchData", "tableView", "viewModel", "isEnabled", "parseJSON", "userName"] {
            XCTAssertNil(replacement(token, ac, centered: true), token)
        }
        XCTAssertEqual(AutocorrectEngine.currentToken(in: "'hello'"), "hello")
        XCTAssertEqual(AutocorrectEngine.currentToken(in: "a `code` hello"), "hello")
    }

    func testSingleShiftBoundaryRequiresCommonWordAndProperName() throws {
        let ac = try corrector()
        for (token, expected) in [("laterMary", "later Mary"), ("andMary", "and Mary"), ("toJohn", "to John"),
                                  ("leaveTom", "leave Tom"), ("andI", "and I")] {
            XCTAssertEqual(replacement(token, ac, centered: true), expected, token)
        }
        for token in ["getUserId", "fetchData", "tableView", "viewModel", "isEnabled", "parseJSON", "userName",
                      "andData", "andM", "andMARY", "qzxMary", "aMary", "x.andMary", "f(andMary", "x->andMary", "`andMary"] {
            XCTAssertNil(replacement(token, ac, centered: true), token)
        }
        ac.suppressAndKeep("andMary")
        XCTAssertNil(replacement("andMary", ac, centered: true))
    }

    func testProperNamePossessivesAndRealWordsEndingInS() throws {
        let ac = try corrector()
        for (token, expected) in [("Marys", "Mary's"), ("Melanies", "Melanie's"), ("Vladimirs", "Vladimir's")] {
            XCTAssertEqual(replacement(token, ac, centered: true), expected, token)
        }
        for token in ["Toms", "James", "Chris", "Thomas", "Paris", "Charles", "Lucas", "Carlos", "Texas", "Mars", "Windows", "Linux", "Notes", "Settings", "Lukas", "Numidians", "Gais"] {
            XCTAssertTrue(ac.knowsAsTyped(token) || ac.decoder?.model.index(of: token.lowercased()) != nil, token)
            XCTAssertNil(ac.properNamePossessive(token), token)
            XCTAssertNil(replacement(token, ac, centered: true), token)
        }
        ac.loadLexiconEntries([("Zelora", "Zelora")])
        XCTAssertEqual(replacement("Zeloras", ac), "Zelora's")
        ac.suppressAndKeep("Marys")
        XCTAssertNil(replacement("Marys", ac))
    }

    func testShiftedPronounNeedsOffCenterTapAndLowercasePredicate() throws {
        let ac = try corrector()
        let keys = try XCTUnwrap(ac.decoderKeys)
        let i = try XCTUnwrap(keys.centres["i"])
        for key: Character in ["j", "o", "u", "k"] {
            let center = try XCTUnwrap(keys.centres[key])
            let near = CGPoint(x: center.x + (i.x - center.x) * 0.45, y: center.y + (i.y - center.y) * 0.45)
            let letter = String(key).uppercased()
            XCTAssertEqual(ac.shiftedPronounRepair(letter, next: "had", taps: [near], keys: keys), "I", letter)
            XCTAssertNil(ac.shiftedPronounRepair(letter, next: "had", taps: [center], keys: keys))
            for next in ["Smith", "Henry", "grade", "Had", "captain"] {
                XCTAssertNil(ac.shiftedPronounRepair(letter, next: next, taps: [near], keys: keys), next)
            }
            XCTAssertNil(replacement(letter, ac), "must wait for the next word")
        }
        ac.setLanguage(.german)
        XCTAssertNil(ac.shiftedPronounRepair("J", next: "had", taps: [i], keys: keys))
    }

    func testUnknownCenterTapNamesAndIdentifiersArePreserved() throws {
        let ac = try corrector()
        for word in ["Rima", "Edmundo", "Adriano", "Mennad", "kubectl", "jsonl", "hxnm", "workerd", "cmake", "xcodegen"] {
            XCTAssertNil(replacement(word, ac, centered: true), word)
        }
        XCTAssertEqual(replacement("teh", ac, centered: true), "the")
    }

    func testShiftedPronounCommitsOnlyOnFollowingSpaceAndCanBeUndone() throws {
        for (next, ending, drift, expected) in [("had", " ", 0.45, "I had "), ("Smith", " ", 0.45, "O Smith "),
                                               ("had", ".", 0.45, "O had."), ("had", " ", 0.0, "O had ")] {
            let ac = try corrector()
            let target = FixtureTextTarget(text: "better than ")
            target.autocapitalizationType = UITextAutocapitalizationType.none
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
            engine.width = 402
            engine.letterOdds = ac.decoder?.model
            var now = 1000.0
            engine.clock = { now }
            engine.configureForField()
            func tap(_ kind: KeyKind, towardI: Double = 0) throws {
                let f = try XCTUnwrap(engine.layout.key(kind)).frame
                let i = engine.layout.key(.character("i"))?.frame ?? f
                let p = CGPoint(x: f.midX + (i.midX - f.midX) * towardI, y: f.midY)
                engine.touchBegan(id: 1, at: p)
                engine.touchEnded(id: 1, at: p)
                now += 0.1
            }
            try tap(.shift)
            try tap(.character("o"), towardI: drift)
            try tap(.space)
            XCTAssertTrue(target.text.hasSuffix("O "), target.text)
            for letter in next {
                if engine.isUppercase != letter.isUppercase { try tap(.shift) }
                try tap(.character(String(letter).lowercased()))
            }
            if ending == " " { try tap(.space) } else {
                try tap(.layerSwitch(.numbers))
                try tap(.character("."))
            }
            XCTAssertEqual(SmartPunctuation.plain(target.text), "better than " + expected)
            if expected == "I had " {
                XCTAssertTrue(engine.undoRetroactiveRepairIfNeeded())
                XCTAssertEqual(SmartPunctuation.plain(target.text), "better than O had ")
            }
        }
    }

    func testContextualMarginRequiresAttestedPairAndAmbiguousTap() throws {
        let ac = try corrector()
        let decoder = try XCTUnwrap(ac.decoder), keys = try XCTUnwrap(ac.decoderKeys)
        let typed = "tour", reading = "your", previous = "of"
        let taps = try typed.map { try XCTUnwrap(keys.centres[$0]) }
        let costs = try XCTUnwrap(TypingDecoder.tapCostMatrix(taps: taps, model: decoder.model, keys: keys, parameters: decoder.parameters))
        XCTAssertEqual(decoder.contextualMargin(7, typed: typed, reading: reading, previous: previous, literalLM: 20, costs: costs, taps: taps, keys: keys), 7)
        var noisy = taps
        let y = try XCTUnwrap(keys.centres["y"])
        noisy[0] = CGPoint(x: (noisy[0].x + y.x) / 2, y: y.y)
        let ambiguous = try XCTUnwrap(TypingDecoder.tapCostMatrix(taps: noisy, model: decoder.model, keys: keys, parameters: decoder.parameters))
        XCTAssertTrue(decoder.model.hasPair(previous, reading))
        XCTAssertEqual(decoder.contextualMargin(7, typed: typed, reading: reading, previous: previous, literalLM: 20, costs: ambiguous, taps: noisy, keys: keys), 5.5)
        XCTAssertEqual(decoder.contextualMargin(7, typed: typed, reading: reading, previous: nil, literalLM: 20, costs: ambiguous, taps: noisy, keys: keys), 7)
        XCTAssertEqual(decoder.contextualMargin(7, typed: typed, reading: reading, previous: previous, literalLM: 0, costs: ambiguous, taps: noisy, keys: keys), 7)
    }

    func testExistingSentenceInitialContextAndQuestionTraps() throws {
        let ac = try corrector()
        XCTAssertEqual(ac.revision(of: "Were", before: "Were", next: "demanding", field: .text, autocorrectionType: .default), "We're")
        XCTAssertEqual(ac.revision(of: "Its", before: "Its", next: "like", field: .text, autocorrectionType: .default), "It's")
        for (word, next) in [("Were", "you"), ("Were", "the"), ("Well", "done"), ("Its", "color")] {
            XCTAssertNil(ac.revision(of: word, before: word, next: next, field: .text, autocorrectionType: .default), word + " " + next)
        }
        for modal in ["will", "could", "may", "must", "to"] {
            XCTAssertNil(replacement("they " + modal + " wed", ac))
            XCTAssertNil(ac.revision(of: "wed", before: "they " + modal + " wed", next: "her", field: .text, autocorrectionType: .default))
        }
    }

    func testTwoLetterTitleCaseRequiresEvidenceBeyondTextChecker() throws {
        let ac = try corrector()
        for unknown in ["js", "jt", "jn", "jf", "zq", "xk"] {
            XCTAssertNil(ac.properNoun(for: unknown), unknown)
            let titled = unknown.prefix(1).uppercased() + unknown.dropFirst()
            XCTAssertFalse(ac.knowsAsTyped(titled), titled)
        }
        // Real two-letter names/words with evidence behave as before.
        XCTAssertEqual(ac.properNoun(for: "jo"), "Jo")
        XCTAssertTrue(ac.knowsAsTyped("Jo"))
        for word in ["al", "Al", "ed", "Ed", "ok", "Ok", "is", "Is"] {
            XCTAssertTrue(ac.knowsAsTyped(word), word)
        }
        // User's own terms (Contacts/lexicon, vocabulary, text replacements, learned words) grant evidence.
        XCTAssertFalse(ac.knowsAsTyped("Jx"))
        XCTAssertNil(ac.properNoun(for: "jx"))
        ac.loadLexiconEntries([("Jx", "Jx")])
        XCTAssertTrue(ac.knowsAsTyped("Jx"))
        XCTAssertEqual(ac.properNoun(for: "jx"), "Jx")
        XCTAssertFalse(ac.knowsAsTyped("Zq"))
        ac.setVocabulary(["Zq"])
        XCTAssertTrue(ac.knowsAsTyped("Zq"))
    }

    func testLowITapTwoLetterWordsAndSameLengthCandidateReservation() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        func run(context: String, letters: String, fx: CGFloat, dy: CGFloat) throws -> String {
            let target = FixtureTextTarget(text: context)
            target.autocapitalizationType = .sentences
            let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: nil))
            ac.contextModel = model
            ac.decoder = TypingDecoder(model: model)
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
            engine.width = 402
            engine.letterOdds = model
            var now = 1_000.0
            engine.clock = { now }
            engine.configureForField()
            let jHit = try XCTUnwrap(engine.layout.key(.character("j"))).hitFrame
            let lowITap = CGPoint(x: jHit.minX + fx * jHit.width, y: jHit.minY + dy)
            func tap(_ point: CGPoint) {
                engine.touchBegan(id: 1, at: point)
                engine.touchEnded(id: 1, at: point)
                now += 0.1
            }
            for ch in letters {
                if ch == "j" {
                    tap(lowITap)
                } else {
                    let k = try XCTUnwrap(engine.layout.key(ch == " " ? .space : .character(String(ch))))
                    tap(CGPoint(x: k.frame.midX, y: k.frame.midY))
                }
            }
            return String(target.text.dropFirst(context.count)).trimmingCharacters(in: .whitespaces)
        }

        // Low i-taps across the measured band (12..26 pt above j's centre, plus fx=0.3 dy=18 where
        // r > 0.25 pitch and origin/dev produced Js/Jt): all eight scenarios resolve to i-words.
        let lowTaps: [(fx: CGFloat, dy: CGFloat)] = [
            (0.5, 6), (0.5, 10), (0.5, 14),
            (0.4, 6), (0.4, 10), (0.4, 14),
            (0.3, 6), (0.3, 10), (0.3, 14), (0.3, 18),
        ]
        for (fx, dy) in lowTaps {
            let label = "fx=\(fx) dy=\(dy)"
            XCTAssertEqual(try run(context: "that ", letters: "js ", fx: fx, dy: dy), "is", "that js \(label)")
            XCTAssertEqual(try run(context: "this ", letters: "js ", fx: fx, dy: dy), "is", "this js \(label)")
            XCTAssertEqual(try run(context: "coffee ", letters: "js ", fx: fx, dy: dy), "is", "coffee js \(label)")
            XCTAssertEqual(try run(context: "", letters: "js ", fx: fx, dy: dy), "Is", "sent Js \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "jt ", fx: fx, dy: dy), "it", "that jt \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "jn ", fx: fx, dy: dy), "in", "that jn \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "jf ", fx: fx, dy: dy), "if", "that jf \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "thjs ", fx: fx, dy: dy), "this", "that thjs \(label)")
        }

        // Near j's centre (r <= 0.25 pitch), bigram-backed taps still resolve via candidate reservation,
        // while unigram "coffee js" stays lowercase "js" (no stray capital "Js").
        for (fx, dy) in [(CGFloat(0.4), CGFloat(18)), (CGFloat(0.5), CGFloat(20))] {
            let label = "fx=\(fx) dy=\(dy)"
            XCTAssertEqual(try run(context: "that ", letters: "js ", fx: fx, dy: dy), "is", "that js \(label)")
            XCTAssertEqual(try run(context: "this ", letters: "js ", fx: fx, dy: dy), "is", "this js \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "jt ", fx: fx, dy: dy), "it", "that jt \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "jn ", fx: fx, dy: dy), "in", "that jn \(label)")
            XCTAssertEqual(try run(context: "that ", letters: "thjs ", fx: fx, dy: dy), "this", "that thjs \(label)")
            XCTAssertEqual(try run(context: "coffee ", letters: "js ", fx: fx, dy: dy), "js", "coffee js \(label)")
        }

        // Direct decoder check on the exact 402-pt i/j spec geometry (i keycap [283, 44, 33.5, 45],
        // j keycap [263.25, 100, 33.5, 45], hit frame [260.25, 94.5, 39.5, 56], pitch 39.5 x 56):
        // at (276.05, 112.5) (fx=0.4, dy=18), `i` costs 7.25 > deletionCost 7.0, yet `it` stays in readings.
        let decoder = TypingDecoder(model: model)
        var centres: [Character: CGPoint] = [:]
        let rows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"]
        let rowY: [CGFloat] = [66.5, 122.5, 178.5]
        for (r, row) in rows.enumerated() {
            for (idx, ch) in row.enumerated() {
                centres[ch] = CGPoint(x: 201 + (CGFloat(idx) - CGFloat(row.count - 1) / 2) * 39.5, y: rowY[r])
            }
        }
        let specKeys = TypingDecoder.Keys(centres: centres, pitch: CGSize(width: 39.5, height: 56), bottomRowY: 178.5)
        let lowI = CGPoint(x: 260.25 + 0.4 * 39.5, y: 94.5 + 18)
        let tCenter = try XCTUnwrap(specKeys.centres["t"])
        let decision = try XCTUnwrap(decoder.decide(taps: [lowI, tCenter], typed: "jt", previous: "that", literalIsValid: false, keys: specKeys))
        XCTAssertEqual(decision.replacement, "it")
        XCTAssertTrue(decision.readings.contains { $0.text == "it" })
    }

    func testPreciseUnknownTwoLetterTokensStayAsTypedAtGeometricCentres() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let tokens = ["qa", "wp", "ig", "yt", "js", "ny", "hq", "gn", "tf", "nl", "zq", "xk", "qx"]
        func typeCentred(_ token: String, context: String) throws -> String {
            let target = FixtureTextTarget(text: context)
            target.autocapitalizationType = .sentences
            let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: nil))
            ac.contextModel = model
            ac.decoder = TypingDecoder(model: model)
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: ac)
            engine.width = 402
            engine.letterOdds = model
            var now = 1_000.0
            engine.clock = { now += 0.1; return now }
            engine.configureForField()
            for ch in token + " " {
                let k = try XCTUnwrap(engine.layout.key(ch == " " ? .space : .character(String(ch))))
                let pt = CGPoint(x: k.frame.midX, y: k.frame.midY)
                engine.touchBegan(id: 1, at: pt)
                engine.touchEnded(id: 1, at: pt)
            }
            return String(target.text.dropFirst(context.count)).trimmingCharacters(in: .whitespaces)
        }
        for tok in tokens {
            XCTAssertEqual(try typeCentred(tok, context: "coffee "), tok, "mid-sentence \(tok)")
            XCTAssertEqual(try typeCentred(tok, context: ""), tok.prefix(1).uppercased() + tok.dropFirst(), "sentence-start \(tok)")
        }

        // Uses geometric key centres, not learned offsets.
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402)))
        let j = try XCTUnwrap(keys.centres["j"])
        let s = try XCTUnwrap(keys.centres["s"])
        XCTAssertTrue(TypingDecoder.arePrecise([j, s], on: "js", keys: keys, maxPitch: AutocorrectEngine.preciseTwoLetterMaxPitch))
        XCTAssertTrue(TypingDecoder.arePrecise([CGPoint(x: j.x + 3, y: j.y - 5), s], on: "js", keys: keys, maxPitch: AutocorrectEngine.preciseTwoLetterMaxPitch))
        XCTAssertFalse(TypingDecoder.arePrecise([CGPoint(x: j.x, y: j.y - 0.30 * keys.pitch.height), s], on: "js", keys: keys, maxPitch: AutocorrectEngine.preciseTwoLetterMaxPitch))

        let ac = try corrector()
        var shifted = keys
        shifted.centres["j"] = CGPoint(x: j.x, y: j.y + 18)
        ac.decoderGeometricKeys = keys
        ac.decoderKeys = shifted
        ac.decoderTaps = [j, s]
        let search = ac.suggestionSearch(token: "js", before: "coffee js", predictionModel: nil)
        XCTAssertTrue(search.valid, "precise geometric hit keeps the real-word wall despite shifted decoderKeys")
    }
}

