import UIKit
import XCTest
@testable import HEX

/// Positive recall, 100+ clean-trap 0.00% false-positive safety, proxy abort guard, host echo,
/// and 1-tap Backspace / strip-pill undo verification for `RetroactiveWordRepair`.
@MainActor
final class RetroactiveRepairTests: XCTestCase {
    private var savedMajorVersion = 0
    /// The typing model every rig of a test reads (Labs › Smart context autocorrect); none by default.
    private var typingModel: (any TypingLMScoring)?

    override func setUp() async throws {
        savedMajorVersion = KeyboardLanguage.systemMajorVersion
        KeyboardLanguage.systemMajorVersion = 27
    }

    override func tearDown() async throws {
        KeyboardLanguage.systemMajorVersion = savedMajorVersion
    }

    @MainActor
    private final class CountingTextTarget: FixtureTextTarget {
        var deleteCalls = 0
        var customBeforeOverride: String??

        override var documentContextBeforeInput: String? {
            if let override = customBeforeOverride { return override }
            return super.documentContextBeforeInput
        }

        override func deleteBackward() {
            deleteCalls += 1
            super.deleteBackward()
        }
    }

    @MainActor
    private struct Rig {
        let target: CountingTextTarget
        let engine: FullKeyboardEngine
        let defaults: UserDefaults
        let suiteName: String
        let advance: (TimeInterval) -> Void

        func cleanup() {
            defaults.removePersistentDomain(forName: suiteName)
        }

        func reset(_ prefix: String = "") {
            target.customBeforeOverride = nil
            target.selectedText = nil
            if engine.layout.layer != .letters { tapKey(.layerSwitch(.letters)) }
            while target.hasText { target.deleteBackward() }
            if !prefix.isEmpty { target.insertText(prefix) }
            target.deleteCalls = 0
            engine.textDidChange()
            advance(1.0)
        }

        func tapPoint(_ point: CGPoint, id: Int = 1) {
            engine.touchBegan(id: id, at: point)
            engine.touchEnded(id: id, at: point)
            advance(0.10)
        }

        func tapKey(_ kind: KeyKind) {
            let f = engine.layout.key(kind)!.frame
            tapPoint(CGPoint(x: f.midX, y: f.midY))
        }

        func typeText(_ s: String) {
            for ch in s {
                if ch == " " {
                    tapKey(.space)
                } else if ch.isLetter {
                    if ch.isUppercase, !engine.isUppercase { tapKey(.shift) }
                    tapKey(.character(String(ch).lowercased()))
                } else {
                    tapKey(.layerSwitch(.numbers))
                    if let key = engine.layout.key(.character(String(ch))) {
                        tapPoint(CGPoint(x: key.frame.midX, y: key.frame.midY))
                    } else {
                        target.insertText(String(ch))
                        engine.textDidChange()
                    }
                    if engine.layout.layer != .letters { tapKey(.layerSwitch(.letters)) }
                }
            }
        }

        func typeWithBoundaryDrift(word: String, driftIndex: Int, toward: Character, alpha: CGFloat) {
            for (idx, ch) in word.enumerated() {
                let key = engine.layout.key(.character(String(ch).lowercased()))!
                var pt = CGPoint(x: key.frame.midX, y: key.frame.midY)
                if idx == driftIndex, let neighbor = engine.layout.key(.character(String(toward).lowercased())) {
                    pt.x += alpha * (neighbor.frame.midX - key.frame.midX)
                    pt.y += alpha * (neighbor.frame.midY - key.frame.midY)
                }
                tapPoint(pt)
            }
        }
    }

    private func makeRig(smartQuotes: UITextSmartQuotesType? = .yes) throws -> Rig {
        let suiteName = "RetroactiveRepairTests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        let target = CountingTextTarget()
        target.autocapitalizationType = UITextAutocapitalizationType.none
        target.smartQuotesType = smartQuotes
        target.documentIdentifier = UUID()
        let checker = SystemTextChecker()
        checker.warmUp()
        let store = LearnedWordsStore(defaults: defaults)
        let autocorrect = AutocorrectEngine(checker: checker, learnedWords: store)
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        autocorrect.contextModel = model
        autocorrect.decoder = TypingDecoder(model: model)
        autocorrect.typingLM = typingModel
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: autocorrect)
        engine.width = 402
        engine.letterOdds = model
        var now: TimeInterval = 1_000
        engine.clock = { now }
        engine.configureForField()
        return Rig(target: target, engine: engine, defaults: defaults, suiteName: suiteName, advance: { now += $0 })
    }

    private static func plain(_ text: String) -> String {
        SmartPunctuation.plain(text)
    }

    // MARK: - 1. Positive Recall + 100+ Clean-Trap Safety Corpus

    func testPositiveAmbiguityRecallAndZeroFalsePositivesOnCleanTrapCorpus() throws {
        let rig = try makeRig()
        defer { rig.cleanup() }

        struct PositiveCase {
            var prefix: String = ""
            var typedFirst: String
            var nextWord: String
            var expected: String
            var drift: (index: Int, toward: Character, alpha: CGFloat)? = nil
        }

        let positives: [PositiveCase] = [
            // Contraction & homophone `t-1` repairs
            .init(typedFirst: "were", nextWord: "going", expected: "we're going "),
            .init(typedFirst: "Were", nextWord: "going", expected: "We're going "),
            .init(typedFirst: "were", nextWord: "here", expected: "we're here "),
            .init(typedFirst: "were", nextWord: "ready", expected: "we're ready "),
            .init(typedFirst: "were", nextWord: "looking", expected: "we're looking "),
            .init(typedFirst: "were", nextWord: "still", expected: "we're still "),
            .init(typedFirst: "were", nextWord: "not", expected: "we're not "),
            .init(typedFirst: "were", nextWord: "working", expected: "we're working "),
            .init(typedFirst: "were", nextWord: "trying", expected: "we're trying "),
            .init(prefix: "i think ", typedFirst: "were", nextWord: "going", expected: "i think we're going "),
            .init(prefix: "glad ", typedFirst: "were", nextWord: "here", expected: "glad we're here "),
            .init(prefix: "if ", typedFirst: "were", nextWord: "going", expected: "if we're going "),
            .init(prefix: "since ", typedFirst: "were", nextWord: "here", expected: "since we're here "),
            .init(typedFirst: "well", nextWord: "see", expected: "we'll see "),
            .init(typedFirst: "Well", nextWord: "see", expected: "We'll see "),
            .init(typedFirst: "well", nextWord: "be", expected: "we'll be "),
            .init(typedFirst: "well", nextWord: "have", expected: "we'll have "),
            .init(typedFirst: "well", nextWord: "get", expected: "we'll get "),
            .init(typedFirst: "well", nextWord: "go", expected: "we'll go "),
            .init(typedFirst: "well", nextWord: "need", expected: "we'll need "),
            .init(typedFirst: "well", nextWord: "make", expected: "we'll make "),
            .init(typedFirst: "well", nextWord: "take", expected: "we'll take "),
            .init(typedFirst: "its", nextWord: "going", expected: "it's going "),
            .init(typedFirst: "its", nextWord: "a", expected: "it's a "),
            .init(prefix: "i think ", typedFirst: "its", nextWord: "broken", expected: "i think it's broken "),
            .init(typedFirst: "ill", nextWord: "be", expected: "I'll be "),
            .init(typedFirst: "shell", nextWord: "be", expected: "she'll be "),
            .init(typedFirst: "hell", nextWord: "be", expected: "he'll be "),
            .init(typedFirst: "wed", nextWord: "love", expected: "we'd love "),
            .init(typedFirst: "lets", nextWord: "go", expected: "let's go "),
            .init(typedFirst: "cant", nextWord: "wait", expected: "can't wait "),
            .init(typedFirst: "your", nextWord: "welcome", expected: "you're welcome "),
            .init(typedFirst: "there", nextWord: "going", expected: "they're going "),
            .init(typedFirst: "their", nextWord: "is", expected: "there is "),
            .init(prefix: "they lost ", typedFirst: "there", nextWord: "keys", expected: "they lost their keys "),
            .init(prefix: "more ", typedFirst: "then", nextWord: "that", expected: "more than that "),
            .init(prefix: "and ", typedFirst: "than", nextWord: "we", expected: "and then we "),
            .init(typedFirst: "youre", nextWord: "mother", expected: "your mother "),
            // Real-word transposition & omission `t-1` repairs
            .init(typedFirst: "form", nextWord: "the", expected: "from the "),
            .init(typedFirst: "Form", nextWord: "the", expected: "From the "),
            .init(prefix: "away ", typedFirst: "form", nextWord: "the", expected: "away from the "),
            .init(prefix: "came ", typedFirst: "form", nextWord: "the", expected: "came from the "),
            .init(prefix: "far ", typedFirst: "form", nextWord: "the", expected: "far from the "),
            .init(prefix: "back ", typedFirst: "form", nextWord: "work", expected: "back from work "),
            .init(prefix: "home ", typedFirst: "form", nextWord: "school", expected: "home from school "),
            .init(typedFirst: "form", nextWord: "here", expected: "from here "),
            .init(typedFirst: "form", nextWord: "my", expected: "from my "),
            .init(prefix: "the ", typedFirst: "untied", nextWord: "states", expected: "the united states "),
            .init(prefix: "the ", typedFirst: "untied", nextWord: "kingdom", expected: "the united kingdom "),
            .init(prefix: "the ", typedFirst: "untied", nextWord: "nations", expected: "the united nations "),
            .init(typedFirst: "dose", nextWord: "not", expected: "does not "),
            .init(typedFirst: "dose", nextWord: "it", expected: "does it "),
            .init(prefix: "what ", typedFirst: "dose", nextWord: "it", expected: "what does it "),
            .init(prefix: "he ", typedFirst: "dose", nextWord: "not", expected: "he does not "),
            .init(prefix: "clinical ", typedFirst: "trail", nextWord: "for", expected: "clinical trial for "),
            .init(prefix: "free ", typedFirst: "trail", nextWord: "period", expected: "free trial period "),
            .init(typedFirst: "sing", nextWord: "up", expected: "sign up "),
            .init(prefix: "stop ", typedFirst: "sing", nextWord: "at", expected: "stop sign at "),
            .init(prefix: "very ", typedFirst: "quite", nextWord: "room", expected: "very quiet room "),
            .init(prefix: "product ", typedFirst: "manger", nextWord: "at", expected: "product manager at "),
            .init(prefix: "general ", typedFirst: "manger", nextWord: "of", expected: "general manager of "),
            .init(prefix: "project ", typedFirst: "manger", nextWord: "for", expected: "project manager for "),
            .init(prefix: "best ", typedFirst: "fried", nextWord: "is", expected: "best friend is "),
            .init(prefix: "my ", typedFirst: "fried", nextWord: "said", expected: "my friend said "),
            // Spatially close boundary-drifted `t-1` runner-ups
            .init(typedFirst: "thus", nextWord: "morning", expected: "this morning ", drift: (2, "i", 0.36)),
            .init(typedFirst: "thus", nextWord: "week", expected: "this week ", drift: (2, "i", 0.36)),
            .init(prefix: "in ", typedFirst: "thus", nextWord: "case", expected: "in this case ", drift: (2, "i", 0.36)),
            .init(typedFirst: "fir", nextWord: "the", expected: "for the ", drift: (1, "o", 0.36)),
            .init(prefix: "waiting ", typedFirst: "fir", nextWord: "you", expected: "waiting for you ", drift: (1, "o", 0.36)),
            .init(prefix: "get ", typedFirst: "put", nextWord: "of", expected: "get out of ", drift: (0, "o", 0.36)),
            .init(prefix: "we ", typedFirst: "live", nextWord: "this", expected: "we love this ", drift: (1, "o", 0.38)),
        ]

        var positiveHits = 0
        for item in positives {
            rig.reset(item.prefix)
            if let drift = item.drift {
                rig.typeWithBoundaryDrift(word: item.typedFirst, driftIndex: drift.index, toward: drift.toward, alpha: drift.alpha)
                rig.tapKey(.space)
                rig.typeText(item.nextWord + " ")
            } else {
                rig.typeText(item.typedFirst + " " + item.nextWord + " ")
            }
            if Self.plain(rig.target.text) == item.expected {
                positiveHits += 1
            }
        }

        // 120+ valid clean-trap phrases that MUST hit 0.00% false flips.
        let cleanTrapPhrases: [String] = [
            "form a ", "form a single line ", "to form a ", "will form a ", "can form the ",
            "fill out the form ", "the form of ", "the form is ", "the form was ", "in good form ",
            "well done ", "well said ", "well known ", "as well as ", "well then ",
            "well you know ", "well no ", "well actually ", "well maybe ", "well now ",
            "sleep well tonight ", "all is well ", "deep well behind ", "wish you well ",
            "were you ", "were you there ", "were they ready ", "were there any ", "were the doors ",
            "were your friends ", "were those yours ", "they were going ", "you were going ",
            "we were going ", "if I were you ", "where were you ", "what were they ",
            "there were two ", "wish you were here ", "books that were read ",
            "with untied laces ", "his untied shoes ",
            "they wed to ", "they wed in ", "newly wed couple ",
            "till hell freezes ", "hell no ", "what the hell is ", "living hell during ",
            "the shell is ", "shell script runs ", "sea shell on ", "egg shell broke ",
            "the id in ", "my id card ", "check your id ", "valid id only ",
            "the dog wagged its tail ", "winter is on its way ", "its tail wagged ",
            "its name was ", "its own weight ", "its battery lasts ", "its first flight ",
            "in its new home ", "for its best ", "at its core ", "by its nature ",
            "like your car ", "your right hand ", "your good friend ", "your new phone ",
            "your old house ", "your turn next ", "in your room ",
            "there is a ", "there are many ", "there were three ", "there seems to ",
            "their house sits ", "their own team ", "their new office ", "their first album ",
            "more than enough ", "better than that ", "rather than wait ", "other than that ",
            "and then we ", "then came the ", "since then we ",
            "a dose of ", "daily dose is ", "second dose was ",
            "hiking trail in ", "the trail of ", "along the trail ",
            "sing a song ", "sing in the ", "to sing along ",
            "quite happy about ", "quite good today ", "quite a surprise ",
            "away in a manger ", "fried chicken and ", "fried rice for ",
            "a fir tree ", "thus far everything ", "put the keys ", "put out the ",
            "live in a ", "he lets us ", "she lets her ", "an ill wind ", "feel ill today ",
            "we should meet before dinner ", "please send the updated notes ",
            "every morning starts with coffee ", "our train leaves around seven ",
            "nothing beats walking through streets ", "make sure your changes compile ",
            "the weather turned warm today ", "bring extra water for hiking ",
            "most bugs hide inside cases ", "keep those tickets inside pockets ",
        ]

        var trapFalseFlips = 0
        var falseFlipDetails: [String] = []
        for phrase in cleanTrapPhrases {
            rig.reset()
            rig.typeText(phrase)
            let got = Self.plain(rig.target.text)
            if got != phrase {
                trapFalseFlips += 1
                falseFlipDetails.append("\(phrase) -> \(got)")
            }
        }

        let recallPct = Double(positiveHits) * 100.0 / Double(positives.count)
        let trapFpPct = Double(trapFalseFlips) * 100.0 / Double(cleanTrapPhrases.count)
        print(String(
            format: "HEX-RETRO-BENCH positives=%d/%d (%.2f%%) traps=%d falseFlips=%d (%.2f%%)",
            positiveHits, positives.count, recallPct, cleanTrapPhrases.count, trapFalseFlips, trapFpPct
        ))

        XCTAssertGreaterThanOrEqual(cleanTrapPhrases.count, 120)
        XCTAssertEqual(trapFalseFlips, 0, "clean traps flipped: \(falseFlipDetails)")
        XCTAssertGreaterThanOrEqual(recallPct, 95.0, "positive recall dropped to \(recallPct)%")
    }

    /// The whole corpus above again with the switch on and the real typing model answering:
    /// the clean traps must stay clean and the repairs must still be made, and then what only
    /// the model's reading of the sentence can tell. Opt-in: `HEX_TYPING_LM_DIR` names the
    /// model's folder.
    func testCleanTrapCorpusStaysCleanWithTheRealTypingModel() throws {
        guard ProcessInfo.processInfo.environment["HEX_TYPING_LM_DIR"]?.isEmpty == false,
              let installed = TypingLMModelStore.installed() else {
            throw XCTSkip("set HEX_TYPING_LM_DIR to a folder with the compiled model and tokenizer.json")
        }
        let suite = "RetroactiveRepairTests-model-\(UUID().uuidString)"
        let own = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { own.removePersistentDomain(forName: suite) }
        let model = KeyboardNeuralLM(execution: .immediate, locate: { installed }, shared: nil, local: own, requiresNeuralEngine: false)
        model.warmUp()
        XCTAssertEqual(model.status, .ready)
        let recorder = RecordingTypingLM(model)
        typingModel = recorder
        defer { typingModel = nil }
        try testPositiveAmbiguityRecallAndZeroFalsePositivesOnCleanTrapCorpus()
        for answer in recorder.answers { print("HEX-RETRO-ASK corpus \(answer)") }
        let corpusAsks = recorder.answers.count

        struct Case {
            var prefix: String
            var typed: String
            var rest: String
            var want: String
            var drift: (index: Int, toward: Character, alpha: CGFloat)? = nil
            /// Asserted; the others are only reported, as the model's own margins decide them.
            var must = true
        }
        // Each is a real word typed for another, which the line before it or the word after tells.
        let cases: [Case] = [
            .init(prefix: "how can we fix ", typed: "thus", rest: "before the release ", want: "how can we fix this before the release ", drift: (2, "i", 0.36)),
            .init(prefix: "wait a little ", typed: "but", rest: "longer please ", want: "wait a little bit longer please ", drift: (1, "i", 0.36)),
            .init(prefix: "of course i ", typed: "live", rest: "you so much ", want: "of course i love you so much ", drift: (1, "o", 0.36)),
            .init(prefix: "my ", typed: "moms", rest: "birthday is tomorrow ", want: "my mom's birthday is tomorrow "),
            .init(prefix: "once ", typed: "were", rest: "done we can leave ", want: "once we're done we can leave ", must: false),
            .init(prefix: "at my ", typed: "friends", rest: "house tonight ", want: "at my friend's house tonight ", must: false),
            .init(prefix: "what the ", typed: "users", rest: "intent is ", want: "what the user's intent is ", must: false),
            // And sentences that are right as typed, with the same off-centre taps.
            .init(prefix: "it was cold and ", typed: "thus", rest: "we stayed inside ", want: "it was cold and thus we stayed inside ", drift: (2, "i", 0.36)),
            .init(prefix: "i like it ", typed: "but", rest: "not today ", want: "i like it but not today ", drift: (1, "i", 0.36)),
            .init(prefix: "we ", typed: "live", rest: "in a small town ", want: "we live in a small town ", drift: (1, "o", 0.36)),
            .init(prefix: "both ", typed: "moms", rest: "were there ", want: "both moms were there "),
            .init(prefix: "all my ", typed: "friends", rest: "came over ", want: "all my friends came over "),
            .init(prefix: "all the ", typed: "users", rest: "agree with that ", want: "all the users agree with that "),
            .init(prefix: "the cat licked ", typed: "its", rest: "paws clean ", want: "the cat licked its paws clean "),
        ]
        func type(_ rig: Rig) -> [String] {
            cases.map { item in
                rig.reset(item.prefix)
                if let drift = item.drift {
                    rig.typeWithBoundaryDrift(word: item.typed, driftIndex: drift.index, toward: drift.toward, alpha: drift.alpha)
                    rig.tapKey(.space)
                } else {
                    rig.typeText(item.typed + " ")
                }
                rig.typeText(item.rest)
                return Self.plain(rig.target.text)
            }
        }
        let rig = try makeRig()
        defer { rig.cleanup() }
        let with = type(rig)
        for answer in recorder.answers.dropFirst(corpusAsks) { print("HEX-RETRO-ASK cases \(answer)") }
        // The same keys with the switch off, for what the model added.
        typingModel = nil
        let plainRig = try makeRig()
        defer { plainRig.cleanup() }
        let without = type(plainRig)
        let right = { (got: [String]) in zip(cases, got).filter { $0.0.want == $0.1 }.count }
        let missed = zip(cases, with).filter { $0.0.want != $0.1 }
        print("HEX-RETRO-MODEL right=\(right(with))/\(cases.count) without=\(right(without))/\(cases.count) missed=\(missed.map(\.1))")
        XCTAssertEqual(missed.filter(\.0.must).map(\.1), [])
        XCTAssertGreaterThan(right(with), right(without), "the model reads what the typing model's word pairs can't")
    }
    // MARK: - 2. Strict Proxy Safety Aborts (WebViews, @mentions, URLs, Emails, Code, Emoji, UTF-16)

    func testStrictProxySafetyGuardsAbortWithZeroDeletes() throws {
        let rig = try makeRig()
        defer { rig.cleanup() }

        // 1. URLs, emails, Safari webSearch, and secure/private fields never rewrite `t-1`.
        for kt in [UIKeyboardType.URL, .emailAddress, .webSearch] {
            let sub = try makeRig()
            defer { sub.cleanup() }
            sub.target.keyboardType = kt
            sub.engine.configureForField()
            sub.typeText("form the ")
            XCTAssertEqual(Self.plain(sub.target.text), "form the ", "must abort in keyboardType=\(kt.rawValue)")
        }

        let secureRig = try makeRig()
        defer { secureRig.cleanup() }
        secureRig.target.isSecureTextEntry = true
        secureRig.engine.configureForField()
        secureRig.typeText("well see ")
        XCTAssertEqual(Self.plain(secureRig.target.text), "well see ")

        // 2. Slack @mentions, #channels, /slash commands, inline code `backticks`, and U+FFFC pills.
        for prefix in ["@", "#", "/", "https://", "user@", "`", "\u{FFFC}"] {
            rig.reset(prefix)
            rig.typeText("form the ")
            XCTAssertEqual(Self.plain(rig.target.text), prefix + "form the ", "must abort after prefix \(prefix.debugDescription)")
            XCTAssertEqual(rig.target.deleteCalls, 0, "must issue 0 deletes after prefix \(prefix.debugDescription)")
        }

        // 3. Adjacent multi-scalar skin-tone & ZWJ emojis without separating space, plus NFD UTF-16 mismatch.
        for emojiPrefix in ["👍🏽", "👨‍👩‍👧‍👦"] {
            rig.reset(emojiPrefix)
            rig.typeText("well see ")
            XCTAssertEqual(Self.plain(rig.target.text), emojiPrefix + "well see ")
            XCTAssertEqual(rig.target.deleteCalls, 0)
        }
        rig.reset()
        rig.typeText("form the")
        rig.target.customBeforeOverride = .some("fo\u{0301}rm the")
        rig.target.deleteCalls = 0
        rig.tapKey(.space)
        rig.target.customBeforeOverride = nil
        XCTAssertEqual(rig.target.deleteCalls, 0, "UTF-16 combining-mark mismatch must abort with 0 deletes")
        XCTAssertEqual(rig.target.text, "form the ")

        // 4. WebView proxy drift / nil context / active selectedText / external cursor move / >5s pause.
        rig.reset()
        rig.typeText("form the")
        rig.target.customBeforeOverride = .some("drifted form the")
        rig.target.deleteCalls = 0
        rig.tapKey(.space)
        rig.target.customBeforeOverride = nil
        XCTAssertEqual(rig.target.deleteCalls, 0, "WebView prefix drift must abort")
        XCTAssertEqual(rig.target.text, "form the ")

        rig.reset()
        rig.typeText("form the")
        rig.target.selectedText = ".com"
        rig.target.deleteCalls = 0
        rig.tapKey(.space)
        XCTAssertEqual(rig.target.deleteCalls, 0, "active selectedText must abort")

        rig.reset()
        rig.typeText("form ")
        rig.advance(5.5)
        rig.typeText("the ")
        XCTAssertEqual(Self.plain(rig.target.text), "form the ", "stale >5s pause must not jump back")

        rig.reset()
        rig.typeText("form ")
        rig.engine.trackpadMovedCursor(by: 0)
        rig.typeText("the ")
        XCTAssertEqual(Self.plain(rig.target.text), "form the ", "trackpad cursor move must abort")

        // 5. Vocabulary, lexicon, and mid-sentence proper nouns stay locked.
        rig.engine.autocorrect.setVocabulary(["Untied"])
        rig.reset("the ")
        rig.typeText("untied states ")
        XCTAssertEqual(Self.plain(rig.target.text), "the Untied states ")
        rig.engine.autocorrect.setVocabulary([])

        rig.reset("ask ")
        rig.typeText("Well see ")
        XCTAssertEqual(Self.plain(rig.target.text), "ask Well see ", "mid-sentence capitalized name stays untouched")
    }

    // MARK: - 3. Host textDidChange Echo, Minimal-Prefix Diff, 1-Tap Backspace & Strip-Pill Undo

    func testHostEchoMinimalDiffOneTapBackspaceAndStripPillUndoSuppressesReflip() throws {
        let rig = try makeRig(smartQuotes: .yes)
        defer { rig.cleanup() }

        // 1. Async host `textDidChange()` echoes after Space on `w_{t-1}` and `w_t` preserve repair + undo,
        //    and minimal-prefix diff keeps shared "we" untouched (deleting only 6 chars "ll see", not 8).
        rig.reset()
        rig.typeText("well ")
        rig.engine.textDidChange()
        rig.typeText("see")
        rig.target.deleteCalls = 0
        rig.tapKey(.space)
        XCTAssertEqual(rig.target.deleteCalls, 6, "shared prefix 'we' must not be deleted")
        XCTAssertEqual(rig.target.text, "we\u{2019}ll see ")
        rig.engine.textDidChange()

        // 2. 1-tap Backspace atomically restores `w_{t-1}` while preserving `w_t` and trailing space,
        //    suppresses re-flipping on retype, and does NOT pollute persistent LearnedWordsStore.
        rig.tapKey(.delete)
        XCTAssertEqual(rig.target.text, "well see ")
        XCTAssertFalse(rig.engine.autocorrect.learnedWords.contains("well"))
        let reapply = try XCTUnwrap(rig.engine.suggestions.first { $0.kind == .secondary && $0.replacement == "we'll see" })

        // Accidental Backspace recovery via `.secondary` chip re-applies the repair cleanly.
        rig.engine.acceptSuggestion(reapply)
        XCTAssertEqual(rig.target.text, "we\u{2019}ll see ")

        // Strip-pill `.revert` undo also restores `w_{t-1}` (preserving `w_t`) and suppresses re-flipping!
        let revertPill = try XCTUnwrap(rig.engine.suggestions.first { $0.kind == .revert })
        XCTAssertEqual(revertPill.replacement, "well see")
        rig.engine.acceptSuggestion(revertPill)
        XCTAssertEqual(rig.target.text, "well see ")

        // Retyping "well see " in the same session stays suppressed (zero nag!).
        rig.typeText("and well see ")
        XCTAssertEqual(Self.plain(rig.target.text), "well see and well see ")

        // Same 1-tap Backspace undo + session suppression on transposition repair ("form the " -> "from the "),
        // plus clause-punctuation commit ("away form the," -> "away from the,").
        rig.reset("away ")
        rig.typeText("form the")
        rig.tapKey(.layerSwitch(.numbers))
        rig.tapKey(.character(","))
        XCTAssertEqual(rig.target.text, "away from the,")
        rig.tapKey(.delete)
        XCTAssertEqual(rig.target.text, "away form the,")
        rig.reset("away ")
        rig.typeText("form the ")
        XCTAssertEqual(rig.target.text, "away form the ", "already-reverted word stays suppressed in session")
        XCTAssertFalse(rig.engine.autocorrect.learnedWords.contains("form"))
    }

    // MARK: - 4. Per-Keystroke Host Echoes & Lagging Empty-Field Proxies

    func testPerKeystrokeHostEchoesPreserveSpatialAutocorrectRetroactiveRepairMergeDoubleSpaceAndManualShift() throws {
        let rig = try makeRig(smartQuotes: .yes)
        defer { rig.cleanup() }

        // Deliver UIKit's async `textDidChange()` echo after EVERY single `insertText` / `deleteBackward`.
        var queuedEchoes = 0
        rig.target.onTextDidChange = {
            queuedEchoes += 1
        }
        func flushEchoes() {
            while queuedEchoes > 0 {
                queuedEchoes -= 1
                rig.engine.textDidChange()
            }
        }
        func tapEchoed(_ kind: KeyKind) {
            rig.tapKey(kind)
            flushEchoes()
        }
        func typeEchoed(_ s: String) {
            for ch in s {
                if ch == " " {
                    tapEchoed(.space)
                } else {
                    if ch.isUppercase, !rig.engine.isUppercase {
                        tapEchoed(.shift)
                    }
                    tapEchoed(.character(String(ch).lowercased()))
                }
            }
        }

        // 1. Spatial Autocorrect mid-word survives per-keystroke echoes ("tje " -> "the ").
        rig.reset()
        rig.target.autocapitalizationType = UITextAutocapitalizationType.none
        rig.engine.configureForField()
        flushEchoes()
        let tKey = try XCTUnwrap(rig.engine.layout.key(.character("t"))).frame
        let hKey = try XCTUnwrap(rig.engine.layout.key(.character("h"))).frame
        let jKey = try XCTUnwrap(rig.engine.layout.key(.character("j"))).frame
        let eKey = try XCTUnwrap(rig.engine.layout.key(.character("e"))).frame
        rig.tapPoint(CGPoint(x: tKey.midX, y: tKey.midY))
        flushEchoes()
        // Tap near the h/j border inside j so Spatial Gaussian + LM picks "the".
        rig.tapPoint(CGPoint(x: jKey.minX + 2, y: hKey.midY))
        flushEchoes()
        rig.tapPoint(CGPoint(x: eKey.midX, y: eKey.midY))
        flushEchoes()
        XCTAssertEqual(rig.engine.tokenTaps.count, 3, "per-keystroke host echoes must not wipe tokenTaps")
        tapEchoed(.space)
        XCTAssertEqual(rig.target.text, "the ")

        // 2. Retroactive `t-1` repair ("well see " -> "we’ll see ") survives echoes on s, e, e.
        rig.reset()
        rig.target.autocapitalizationType = UITextAutocapitalizationType.none
        rig.engine.configureForField()
        flushEchoes()
        typeEchoed("well see ")
        XCTAssertEqual(rig.target.text, "we\u{2019}ll see ")

        // 3. Space-Merge ("the deli ate " -> "the delicate ") survives echoes on a, t, e.
        rig.reset()
        rig.target.autocapitalizationType = UITextAutocapitalizationType.none
        rig.engine.configureForField()
        flushEchoes()
        typeEchoed("the ")
        for ch in "deli" {
            let f = try XCTUnwrap(rig.engine.layout.key(.character(String(ch)))).frame
            rig.tapPoint(CGPoint(x: f.midX, y: f.midY))
            flushEchoes()
        }
        let cFrame = try XCTUnwrap(rig.engine.layout.key(.character("c"))).frame
        let spaceFrame = try XCTUnwrap(rig.engine.layout.key(.space)).hitFrame
        rig.tapPoint(CGPoint(x: cFrame.midX, y: spaceFrame.minY + 1))
        flushEchoes()
        for ch in "ate" {
            let f = try XCTUnwrap(rig.engine.layout.key(.character(String(ch)))).frame
            rig.tapPoint(CGPoint(x: f.midX, y: f.midY))
            flushEchoes()
        }
        tapEchoed(.space)
        XCTAssertEqual(rig.target.text, "the delicate ")

        // 4. Double-Space Period survives Space echo within 0.35 s.
        rig.reset()
        rig.target.autocapitalizationType = .sentences
        rig.engine.configureForField()
        flushEchoes()
        typeEchoed("Hi")
        tapEchoed(.space)
        rig.advance(0.15)
        tapEchoed(.space)
        XCTAssertEqual(rig.target.text, "Hi. ")

        // 5. Manual Shift mid-sentence survives host `textDidChange()`.
        typeEchoed("there ")
        tapEchoed(.shift)
        rig.engine.textDidChange()
        XCTAssertTrue(rig.engine.isUppercase, "manual shift must survive textDidChange()")
        typeEchoed("bob")
        XCTAssertEqual(rig.target.text, "Hi. There Bob")
    }

    func testLaggingEmptyFieldProxyPreventsDoubleCapitalAndCurlsSmartPunctuation() throws {
        @MainActor
        final class EmptyLaggingProxy: FixtureTextTarget {
            var lagsAll = true
            override var hasText: Bool { lagsAll ? false : super.hasText }
            override var documentContextBeforeInput: String? { lagsAll ? nil : super.documentContextBeforeInput }
        }

        let proxy = EmptyLaggingProxy()
        proxy.autocapitalizationType = .sentences
        proxy.smartQuotesType = .yes
        let ac = AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: UserDefaults(suiteName: "hex.emptyLag.\(UUID().uuidString)")!))
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: proxy, autocorrect: ac)
        engine.width = 393
        var t: TimeInterval = 50
        engine.clock = { t }
        engine.configureForField()

        func tap(_ kind: KeyKind, id: Int = 1) {
            let k = engine.layout.key(kind)!
            let p = CGPoint(x: k.frame.midX, y: k.frame.midY)
            engine.touchBegan(id: id, at: p)
            engine.touchEnded(id: id, at: p)
            t += 0.05
        }

        // Empty-field WKWebView/Spotlight proxy reporting hasText == false & nil context must not produce "HEllo".
        for ch in "hello" { tap(.character(String(ch))) }
        XCTAssertEqual(proxy.text, "Hello", "second letter must not double-capitalize on lagging !hasText proxy")

        // Lagging apostrophe curls to ’ (not opening ‘) and suggestion space drops before comma.
        tap(.space)
        for ch in "don" { tap(.character(String(ch))) }
        tap(.layerSwitch(.numbers))
        tap(.character("'"))
        tap(.character("t"))
        XCTAssertEqual(proxy.text, "Hello don\u{2019}t")

        tap(.space)
        engine.insertPicked("world")
        XCTAssertEqual(proxy.text, "Hello don\u{2019}t world ")
        tap(.layerSwitch(.numbers))
        tap(.character(","))
        XCTAssertEqual(proxy.text, "Hello don\u{2019}t world,", "dropsSuggestionSpace must read typingContext on lagging proxy")
    }

    // MARK: - 5. Labs › Smart context autocorrect (the neural typing model's seam)

    /// A typing model that says what a test tells it to, and notes what it was asked.
    private final class FakeTypingLM: TypingLMScoring, @unchecked Sendable {
        /// ln P(word) by left context (`TypingLMContext.key`).
        var odds: [String: [String: Double]] = [:]
        /// ln P of a clause, as "left|word|right".
        var clauses: [String: Double] = [:]
        /// Answers wait for `release`, as the real model's come a moment later.
        var holdsAnswers = false
        private(set) var prefetched: [String] = []
        private(set) var asked: [(left: String, candidates: [String], right: String)] = []
        private(set) var cleared = 0
        private var held: [() -> Void] = []

        func prefetchBoundary(leftContext: String) {
            prefetched.append(leftContext)
        }

        func snapshot(leftContext: String) -> TypingLMSnapshot? {
            let key = TypingLMContext.key(leftContext)
            guard !key.isEmpty, let table = odds[key] else { return nil }
            return TypingLMSnapshot(contextKey: key) { word, _ in table[word.lowercased()] }
        }

        func scoreClause(
            left: String, candidates: [String], right: String,
            completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
        ) {
            asked.append((left, candidates, right))
            let key = TypingLMContext.key(left)
            var scores: [String: Double] = [:]
            for candidate in candidates {
                scores[candidate] = clauses["\(key)|\(candidate)|\(right)"]
            }
            let answer = { MainActor.assumeIsolated { completion(scores) } }
            if holdsAnswers { held.append(answer) } else { answer() }
        }

        func release() {
            let waiting = held
            held = []
            waiting.forEach { $0() }
        }

        func clearPrefetch() {
            cleared += 1
        }
    }

    /// The real typing model, noting each clause it is asked about and how it answered: the
    /// candidates' odds against the typed word's, in nats.
    private final class RecordingTypingLM: TypingLMScoring, @unchecked Sendable {
        private let inner: any TypingLMScoring
        private(set) var answers: [String] = []

        init(_ inner: any TypingLMScoring) {
            self.inner = inner
        }

        func prefetchBoundary(leftContext: String) {
            inner.prefetchBoundary(leftContext: leftContext)
        }

        func snapshot(leftContext: String) -> TypingLMSnapshot? {
            inner.snapshot(leftContext: leftContext)
        }

        func scoreClause(
            left: String, candidates: [String], right: String,
            completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
        ) {
            inner.scoreClause(left: left, candidates: candidates, right: right) { scores in
                let typed = candidates.first.flatMap { scores?[$0] }
                let gains = candidates.dropFirst().map { candidate -> String in
                    guard let typed, let score = scores?[candidate] else { return "\(candidate) ?" }
                    return String(format: "%@ %+.1f", candidate, score - typed)
                }
                self.answers.append("\(TypingLMContext.key(left))|\(candidates.first ?? "")|\(right): \(gains.joined(separator: ", "))")
                completion(scores)
            }
        }

        func clearPrefetch() {
            inner.clearPrefetch()
        }
    }
    func testTypingModelContextIsTheLineBeforeTheWordAndNeverItsFirstWord() {
        XCTAssertEqual(TypingLMContext.key(""), "")
        XCTAssertEqual(TypingLMContext.key("   "), "")
        XCTAssertEqual(TypingLMContext.key("how can we fix "), "how can we fix")
        XCTAssertEqual(TypingLMContext.key("first line\n"), "", "a new line starts over")
        XCTAssertEqual(TypingLMContext.key("first line\nand then "), "and then")
        XCTAssertEqual(TypingLMContext.key("she said \u{201C}isn\u{2019}t it "), "she said \"isn't it", "typographic quotes read as plain ones")
        let long = String(repeating: "word ", count: 80)
        let key = TypingLMContext.key(long)
        XCTAssertLessThanOrEqual(key.count, TypingLMContext.maxCharacters)
        XCTAssertTrue(key.hasPrefix("word") && key.hasSuffix("word"), "cut at a word's start")
        // The blend never costs more than its cap through the neural model, and is the typing
        // model's own cost where the two agree.
        XCTAssertEqual(TypingLMBlend.cost(hextm: 10, logProb: -10), 10, accuracy: 1e-9)
        XCTAssertEqual(TypingLMBlend.cost(hextm: 10, logProb: -40), 0.35 * 10 + 0.65 * 18, accuracy: 1e-9)
        XCTAssertEqual(TypingLMBlend.cost(hextm: 10, logProb: 0.5), 3.5, accuracy: 1e-9)
    }

    func testTypingModelIsHandedOnlyFieldsItMayReadAndWithoutAnswersTypesAsBefore() throws {
        // Off, and on with nothing answered, type the same.
        let phrases = ["form the ", "well see ", "the untied states ", "were you there ", "its a trap ", "teh quick brwon fox "]
        func typed(_ model: FakeTypingLM?) throws -> [String] {
            let rig = try makeRig()
            defer { rig.cleanup() }
            rig.engine.autocorrect.typingLM = model
            return phrases.map {
                rig.reset()
                rig.typeText($0)
                return rig.target.text
            }
        }
        let silent = FakeTypingLM()
        XCTAssertEqual(try typed(silent), try typed(nil))
        XCTAssertFalse(silent.prefetched.isEmpty, "a text field hands its word boundaries over")
        XCTAssertTrue(silent.prefetched.contains("form "), "the text before the word under way: \(silent.prefetched.prefix(8))")

        // Never a secure, password, code or address field, or one that turns autocorrection off.
        let configure: [(String, (CountingTextTarget) -> Void)] = [
            ("secure", { $0.isSecureTextEntry = true }),
            ("no autocorrection", { $0.autocorrectionType = .no }),
            ("password", { $0.textContentType = .password }),
            ("new password", { $0.textContentType = .newPassword }),
            ("one-time code", { $0.textContentType = .oneTimeCode }),
            ("card number", { $0.textContentType = .creditCardNumber }),
            ("username", { $0.textContentType = .username }),
            ("email content", { $0.textContentType = .emailAddress }),
            ("url keyboard", { $0.keyboardType = .URL }),
            ("email keyboard", { $0.keyboardType = .emailAddress }),
        ]
        for (name, apply) in configure {
            let rig = try makeRig()
            defer { rig.cleanup() }
            let model = FakeTypingLM()
            // Answers that would change the text if they were read.
            model.odds = ["how can we fix": ["this": -1, "thus": -17]]
            model.clauses = ["what the|users|intent": -30, "what the|user's|intent": -10]
            rig.engine.autocorrect.typingLM = model
            apply(rig.target)
            rig.engine.configureForField()
            rig.target.insertText("how can we fix ")
            rig.engine.textDidChange()
            rig.typeWithBoundaryDrift(word: "thus", driftIndex: 2, toward: "i", alpha: 0.36)
            rig.tapKey(.space)
            rig.typeText("what the users intent ")
            XCTAssertTrue(model.prefetched.isEmpty, "\(name): handed \(model.prefetched)")
            XCTAssertTrue(model.asked.isEmpty, name)
            XCTAssertFalse(rig.engine.autocorrect.typingLMReadsField, name)
            XCTAssertTrue(rig.target.text.contains("thus") && rig.target.text.contains("users"), "\(name): \(rig.target.text)")
        }

        // Moving into such a field drops what the model held.
        let rig = try makeRig()
        defer { rig.cleanup() }
        let model = FakeTypingLM()
        rig.engine.autocorrect.typingLM = model
        rig.typeText("hello ")
        XCTAssertTrue(rig.engine.autocorrect.typingLMReadsField)
        rig.target.isSecureTextEntry = true
        rig.engine.configureForField()
        XCTAssertFalse(rig.engine.autocorrect.typingLMReadsField)
        XCTAssertEqual(model.cleared, 1)
    }

    func testTypingModelOddsCorrectARealWordOnlyPastBothMargins() throws {
        let rig = try makeRig()
        defer { rig.cleanup() }
        let model = FakeTypingLM()
        rig.engine.autocorrect.typingLM = model
        // "thus" with its u a third of the way to i, after a word the typing model has no
        // pair for either way, so its own costs leave the word alone. (A context names its
        // odds, as the real model's do, so each case has its own.)
        func type(after context: String, _ odds: [String: Double]?) -> String {
            rig.reset(context + " ")
            model.odds = odds.map { [context: $0] } ?? [:]
            rig.typeWithBoundaryDrift(word: "thus", driftIndex: 2, toward: "i", alpha: 0.36)
            rig.tapKey(.space)
            return Self.plain(rig.target.text)
        }
        XCTAssertEqual(type(after: "quartz", nil), "quartz thus ", "no answer: the typing model's own decision")
        XCTAssertEqual(type(after: "basalt", ["this": -2]), "basalt thus ", "without the typed word's own odds nothing is blended")
        XCTAssertEqual(type(after: "granite", ["this": -2, "thus": -4.5]), "granite thus ", "preferred, but not by the neural margin")
        XCTAssertEqual(type(after: "pumice", ["this": -2, "thus": -13.3]), "pumice this ")
        // One of your own words is never argued with.
        rig.engine.autocorrect.loadLexiconEntries([(userInput: "thus", documentText: "thus")])
        XCTAssertEqual(type(after: "gneiss", ["this": -2, "thus": -13.3]), "gneiss thus ")
    }

    func testTypingModelRepairsTheWordBeforeOnlyWhileTheFieldReadsTheSameAndUndoesInOneTap() throws {
        let rig = try makeRig(smartQuotes: .yes)
        defer { rig.cleanup() }
        let model = FakeTypingLM()
        rig.engine.autocorrect.typingLM = model
        model.clauses = [
            "what the|users|intent": -20, "what the|user's|intent": -14,
            "all the|users|agree": -12, "all the|user's|agree": -19,
            "see the|users|intent": -20, "see the|user's|intent": -17,
        ]

        // 1. The apostrophe the letters leave out, once the next word says so; never a
        //    spelling the model wasn't asked about, and never below its margin.
        rig.reset("what the ")
        rig.typeText("users intent ")
        XCTAssertEqual(rig.target.text, "what the user\u{2019}s intent ")
        let question = try XCTUnwrap(model.asked.last)
        XCTAssertEqual(question.left, "what the ")
        XCTAssertEqual(question.candidates.first, "users", "what was typed comes first")
        XCTAssertTrue(question.candidates.contains("user's"), "then what its taps and letters could also spell: \(question.candidates)")
        XCTAssertEqual(question.right, "intent")
        rig.reset("all the ")
        rig.typeText("users agree ")
        XCTAssertEqual(rig.target.text, "all the users agree ")
        rig.reset("see the ")
        rig.typeText("users intent ")
        XCTAssertEqual(rig.target.text, "see the users intent ", "3 nats is under the margin")

        // 2. One tap of delete takes it back, the strip offers the same, and it stays as typed after.
        rig.reset("what the ")
        rig.typeText("users intent ")
        let pill = try XCTUnwrap(rig.engine.suggestions.first { $0.kind == .revert })
        XCTAssertEqual(pill.replacement, "users intent")
        rig.tapKey(.delete)
        XCTAssertEqual(rig.target.text, "what the users intent ")
        XCTAssertFalse(rig.engine.autocorrect.learnedWords.contains("users"))
        rig.reset("what the ")
        rig.typeText("users intent ")
        XCTAssertEqual(rig.target.text, "what the users intent ", "taken back once, left alone for the session")

        // 3. An answer that comes after anything changed is dropped: a key, the cursor, time, the field.
        let late = try makeRig()
        defer { late.cleanup() }
        let slow = FakeTypingLM()
        slow.holdsAnswers = true
        slow.clauses = model.clauses
        late.engine.autocorrect.typingLM = slow
        func ask() {
            late.reset("what the ")
            late.typeText("users intent ")
            late.target.deleteCalls = 0
        }
        ask()
        slow.release()
        XCTAssertEqual(Self.plain(late.target.text), "what the user's intent ", "nothing changed: applied when it arrives")
        ask()
        late.tapKey(.character("i"))
        slow.release()
        XCTAssertEqual(late.target.text, "what the users intent i")
        XCTAssertEqual(late.target.deleteCalls, 0)
        ask()
        late.engine.trackpadMovedCursor(by: 0)
        slow.release()
        XCTAssertEqual(late.target.text, "what the users intent ")
        ask()
        late.advance(6)
        slow.release()
        XCTAssertEqual(late.target.text, "what the users intent ", "older than the repair's five seconds")
        ask()
        late.target.selectedText = "intent"
        slow.release()
        XCTAssertEqual(late.target.text, "what the users intent ")
        late.target.selectedText = nil
        ask()
        late.target.isSecureTextEntry = true
        late.engine.configureForField()
        slow.release()
        XCTAssertEqual(late.target.text, "what the users intent ")
        XCTAssertEqual(late.target.deleteCalls, 0)

        // 4. A word with nothing else its taps or letters could spell, one you kept, and a name
        //    mid-sentence are never asked about.
        let guarded = try makeRig()
        defer { guarded.cleanup() }
        let quiet = FakeTypingLM()
        guarded.engine.autocorrect.typingLM = quiet
        guarded.reset("what the ")
        guarded.typeText("blue intent ")
        guarded.reset("what the ")
        guarded.typeText("Users intent ")
        guarded.engine.autocorrect.suppressAndKeep("users")
        guarded.reset("what the ")
        guarded.typeText("users intent ")
        XCTAssertTrue(quiet.asked.isEmpty, "\(quiet.asked)")
    }}
