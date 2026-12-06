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
}

