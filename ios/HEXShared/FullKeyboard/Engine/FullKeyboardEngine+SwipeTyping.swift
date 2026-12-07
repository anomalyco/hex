import QuartzCore
import UIKit

/// Settings › Keyboard › Swipe typing's read side: the word a swipe types and the readings the
/// strip offers for it, and how a reading is cased. The touch and decoding side is
/// `SwipeTyping`; the swipe state (`swipedWord`, `isSwiping`, `swipePreview`) and the methods
/// that change it stay in `FullKeyboardEngine`, since extensions hold no stored properties and
/// that state's setter is file-scoped.
@MainActor
extension FullKeyboardEngine {
    /// The word a swipe just typed, until anything else changes the text: delete takes it
    /// back whole, space never autocorrects it, and the strip offers the swipe's other
    /// readings, any of which takes its place.
    struct SwipedWord: Equatable {
        /// What the swipe put in: a space when one was needed, then the word.
        var inserted: String
        var word: String
        /// The text before and after the cursor right after it went in, as Hex expects the host
        /// to report them: an update that matches is the echo of Hex's own edit (`hostEchoed`).
        var before: String?
        var after: String?
        /// Its other readings, cased as the word is, best first.
        var alternatives: [String]
        /// Rendered form written into the proxy (preserving curly apostrophes) for retroactive repair.
        var rawWord: String = ""
        /// True when Shift or sentence-start auto-cap capitalised the swipe (vs proper-noun casing).
        var capital: Bool = false
        /// Active `.hextm` language weight from the swipe's decode, for scaling `deltaTouch`.
        var lmWeight: Double = 1.45
        /// Top runner-up geometric swipe candidates for retroactive `t-1` neural repair (empty when LM is off).
        var repairCandidates: [RetroactiveWordRepair.Candidate] = []
        var at: TimeInterval = 0
        var selectionEpoch: UInt64 = 0
        var document: UUID? = nil
    }

    /// Words taken back right after a swipe typed them, at one place in the text: the next
    /// swipe there types its next reading instead, and the strip may still offer them (Record
    /// typing logs: "two" swiped three times running for "yep", with "yep" in the strip). Taken
    /// back: delete took the whole word back, or deletes took out all its letters (Settings ›
    /// Labs › Delete swiped words letter by letter), with nothing else typed since the
    /// swipe. One place: the text before it is the same, trailing spaces aside, in the same
    /// field. Every word taken back there in a row counts. Any other edit (a letter, a space,
    /// punctuation, a pick from the strip), a swipe somewhere else or another field forgets
    /// them. Only which reading goes in changes; the decoder's readings for a path don't.
    @MainActor
    final class SwipeRetries {
        private var place: String?
        /// Lowercased, the first taken back first.
        private var words: [String] = []
        /// A swiped word deletes are taking out one character at a time: its place, the word,
        /// the characters left (the word and the space the swipe added) and that space's length.
        private var deleting: (place: String?, word: String, left: Int, space: Int)?
        /// The next edit is this record's own (a swipe here, or a delete taking a swiped word
        /// back), not one that forgets it.
        private var ownEdit = false

        /// Lowercased words currently rejected at `before`'s position.
        func rejectedWords(before: String?) -> Set<String> {
            guard !words.isEmpty, Self.place(of: before) == place else { return [] }
            return Set(words)
        }

        /// `readings` with the words taken back where `before` ends moved after the others.
        func reordered(_ readings: [String], before: String?) -> [String] {
            guard !words.isEmpty, Self.place(of: before) == place else { return readings }
            return readings.filter { !words.contains($0.lowercased()) } + readings.filter { words.contains($0.lowercased()) }
        }

        /// `reordered`, for a swipe going in now; one somewhere else forgets the words.
        func typing(_ readings: [String], before: String?) -> [String] {
            guard !readings.isEmpty else { return readings }
            deleting = nil
            if Self.place(of: before) == place { ownEdit = true } else { forget() }
            return reordered(readings, before: before)
        }

        /// Delete took back the whole word `swiped` typed.
        func tookBack(_ swiped: SwipedWord) {
            took(swiped.word, at: Self.place(of: swiped.before.map { String($0.dropLast(swiped.inserted.count)) }))
        }

        /// A delete is about to go; `swiped` is the word a swipe just typed when this delete
        /// starts taking it out one character at a time.
        func willDelete(letterOf swiped: SwipedWord?) {
            if let swiped {
                let place = Self.place(of: swiped.before.map { String($0.dropLast(swiped.inserted.count)) })
                deleting = (place, swiped.word, swiped.inserted.count, swiped.inserted.count - swiped.word.count)
            }
            guard var pending = deleting else { return }
            pending.left -= 1
            ownEdit = true
            if pending.left == pending.space { took(pending.word, at: pending.place) }
            deleting = pending.left > 0 ? pending : nil
        }

        /// The keys edited the text (`FullKeyboardEngine.didEdit`).
        func edited() {
            if ownEdit { ownEdit = false } else { forget() }
        }

        func forget() {
            place = nil
            words = []
            deleting = nil
            ownEdit = false
        }

        private func took(_ word: String, at place: String?) {
            if place != self.place { words = [] }
            self.place = place
            words.append(word.lowercased())
            ownEdit = true
        }

        /// A real iPhone reports nothing before the cursor in an empty field (nil, where a
        /// swipe's record keeps ""): the same place.
        private static func place(of before: String?) -> String {
            var text = before ?? ""
            while text.last == " " { text.removeLast() }
            return text
        }
    }

    /// Whether a letter touch may become a swipe now: on the letters page of a text or web
    /// search field (not an address or a URL), with no accent menu open.
    var allowsSwipes: Bool {
        layerState.layer == .letters && field.takesWords && activeAccentMenu == nil
    }

    /// The letter keys a swipe is read against, where they're drawn.
    var swipeKeys: TypingDecoder.Keys {
        TypingDecoder.Keys(layout: layout) ?? TypingDecoder.Keys(centres: [:], pitch: .zero, bottomRowY: 0)
    }

    /// Text before a swipe going in now, normalised to end at the word boundary right after
    /// the committed word (including the implicit pending space the next swipe will insert).
    var swipeLeftContext: String {
        let before = typingContext ?? ""
        return SwipeTyping.needsSpace(before: before) ? before + " " : before
    }

    /// Non-blocking neural LM snapshot for `leftContext`, or `nil` on word 0, when Smart context
    /// autocorrect is off, in a protected field, or while a prefetch is still in flight.
    func swipeNeuralSnapshot(leftContext: String) -> TypingLMSnapshot? {
        guard autocorrect.typingLMReadsField, let typingLM = autocorrect.typingLM,
              !TypingLMContext.key(leftContext).isEmpty else { return nil }
        return typingLM.snapshot(leftContext: leftContext)
    }

    /// The word before a swipe's, lowercased, when only spaces (or the one the swipe will
    /// add) come between them.
    var swipePreviousWord: String? {
        AutocorrectEngine.previousWord(swipeLeftContext, token: "")
    }

    /// Whether a swipe going in now begins a sentence, independent of Shift or the field's
    /// auto-capitalisation mode.
    var swipeStartsSentence: Bool {
        AutoCapitalization.shouldCapitalize(mode: .sentences, before: swipeLeftContext, hasText: true)
    }

    /// The strip while swiping (the word so far) and right after (the other readings, the
    /// likeliest in the centre slot); nil otherwise.
    var swipeSuggestions: [KeyboardSuggestion]? {
        if isSwiping {
            return swipePreview.map { [KeyboardSuggestion(displayText: $0, replacement: $0, kind: .primary(autoReplace: true))] } ?? []
        }
        guard let swipedWord, activeRetroactiveUndo == nil, activeRetroactiveReapply == nil else { return nil }
        let items = swipedWord.alternatives.prefix(3).map { KeyboardSuggestion(displayText: $0, replacement: $0, kind: .swiped) }
        return items.count >= 2 ? [items[1], items[0]] + items.dropFirst(2) : items
    }

    /// `words` that may be offered after the word before (`AutocorrectEngine.mayOffer`), once each.
    func swipeReadings(_ words: [String]) -> [String] {
        let previous = swipePreviousWord
        var seen = Set<String>()
        return words.filter { autocorrect.mayOffer($0, after: previous) && seen.insert($0.lowercased()).inserted }
    }

    /// Whether a swiped word starts with a capital: shift (one-shot, held, caps lock, or
    /// automatic), or the automatic capital the space the swipe adds brings ("Hi." then a
    /// swipe types " There").
    var swipeCapital: Bool {
        if shift.isUppercase { return true }
        guard shift.state == .off, !shift.isHeld else { return false }
        let before = typingContext
        guard SwipeTyping.needsSpace(before: before) else { return false }
        return AutoCapitalization.shouldCapitalize(
            mode: autoCapitalizationMode,
            before: (before ?? "") + " ",
            hasText: true
        )
    }

    /// A reading as it's typed: all capitals with caps lock, a capital first letter with
    /// `capital`, else the model's own spelling ("chatgpt" -> "ChatGPT") or a name the
    /// dictionary only knows capitalised ("monday" -> "Monday").
    /// One of your own words with a capital that is also a common word (a Contacts name such
    /// as "Bell" or "Will") is written as the sentence needs it, as Apple's keyboard swipes
    /// "the bell rang" beside a contact Kate Bell (`AutocorrectEngine.withoutStrayCapital`).
    /// With Auto-capitalization off, no capital you didn't ask for ("i'm", "monday"), but
    /// your own spellings keep theirs.
    func swipeCased(_ word: String, capital: Bool) -> String {
        if shift.state == .locked { return word.uppercased() }
        guard let first = word.first else { return word }
        if capital { return first.uppercased() + word.dropFirst() }
        if !autoCapitalizes {
            return autocorrect.isOwnSpelling(word) ? word : word.lowercased()
        }
        if let spelled = autocorrect.modelSpelling(of: word) { return spelled }
        if swipeReadsAsName(word) { return first.uppercased() + word.dropFirst() }
        return autocorrect.withoutStrayCapital(word, typed: "")
    }

    /// The strip's other readings after a swipe, cased as its word is (`readings` best first,
    /// the first the one typed). A reading that is a text replacement's shortcut shows as its
    /// replacement ("home" as "at my house"), the swiped word's first, as Apple's keyboard
    /// offers one after a swipe (black box, iOS 27.2); space never puts it in.
    func swipeAlternatives(_ readings: [String], capital: Bool) -> [String] {
        func replacement(_ reading: String) -> String? {
            guard target.autocorrectionType != .no else { return nil }
            let typed = capital ? reading.prefix(1).uppercased() + reading.dropFirst() : reading
            guard let replaced = autocorrect.textReplacement(before: typed), replaced.typed.count == typed.count else { return nil }
            return replaced.replacement
        }
        var out: [String] = []
        if let first = readings.first, let phrase = replacement(first) { out.append(phrase) }
        for reading in readings.dropFirst() {
            let item = replacement(reading) ?? swipeCased(reading, capital: capital)
            if !out.contains(item) { out.append(item) }
        }
        return Array(out.prefix(3))
    }

    /// Whether a swipe's reading, as the model spells it (lowercase), is a word the dictionary
    /// knows only with a capital: a name, day or place ("monday"), or an abbreviation.
    func swipeReadsAsName(_ word: String) -> Bool {
        guard autocorrect.hasDictionary, word == word.lowercased(), word.count >= 2, let first = word.first else { return false }
        return autocorrect.checker.isWordValid(first.uppercased() + word.dropFirst()) && !autocorrect.checker.isWordValid(word)
    }

    /// What goes against a swiped word, as on Apple's keyboard: closing punctuation and
    /// brackets, an apostrophe, a hyphen and a slash (`attachesAfterWord` also joins closing `"`).
    static let swipeJoiners: Set<Character> = SmartPunctuation.swipeJoiners

    /// A letter touch became a swipe: its key no longer types.
    func beginSwipe(touchID id: Int) {
        guard touches.removeValue(forKey: id) != nil else { return }
        touchOrder.removeAll { $0 == id }
        isSwiping = true
        swipePreview = nil
        syncTypingLM(before: swipeLeftContext)
        typingLog?.ui("swipe_start", [TypingLogField("id", .int(id))])
        refreshSuggestions()
        onChange?()
    }

    /// The swipe under way reads as `words` so far (best first): the strip shows the first
    /// that may be offered.
    func showSwipePreview(_ words: [String]) {
        guard isSwiping else { return }
        let next = swipeRetries.reordered(swipeReadings(words), before: typingContext).first.map { swipeCased($0, capital: swipeCapital) }
        guard next != swipePreview else { return }
        swipePreview = next
        refreshSuggestions()
    }

    /// A swipe ended. `words` are its readings, best first (none when it was cancelled): the
    /// first that may be offered goes in, after a space unless the text before ends in one or
    /// in opening punctuation, as Apple's keyboard types a swiped word, with a capital when
    /// shift is on (all capitals with caps lock); the next three wait in the strip.
    func endSwipe(
        typing words: [String],
        points: Int,
        decodeTime: TimeInterval?,
        topScore: Double? = nil,
        margin: Double? = nil,
        scoredCandidates: [SwipeDecoder.Candidate] = [],
        leftContext: String? = nil,
        neuralDiagnostic: SwipeNeuralBlend.Diagnostic? = nil
    ) {
        guard isSwiping else { return }
        isSwiping = false
        swipePreview = nil
        // The finger came up off a key: a quick tap on the strip's lower half next is a key.
        lastKeyTouchAt = clock()
        let retryRejected = swipeRetries.rejectedWords(before: typingContext)
        let bigramPick: String? = if typingLog != nil, let neuralDiagnostic {
            swipeRetries.reordered(swipeReadings(neuralDiagnostic.bigramReadings), before: typingContext).first
        } else {
            nil
        }
        let readings = swipeRetries.typing(swipeReadings(words), before: typingContext)
        if let log = typingLog {
            log.ui("swipe_end", [
                TypingLogField("points", .int(points)),
                TypingLogField("topScore", topScore.map { .number($0, places: 4) } ?? .null),
                TypingLogField("margin", margin.map { .number($0, places: 4) } ?? .null),
                TypingLogField("partnerLanguage", .text(autocorrect.partner?.language.rawValue)),
                // This is the committed decoder rank, not a ground-truth accuracy label.
                TypingLogField("chosenRank", readings.isEmpty ? .string("miss") : .int(1)),
                TypingLogField("ms", decodeTime.map { .ms($0 * 1000) } ?? .null),
                TypingLogField("readings", .strings(Array(readings.prefix(4)))),
            ])
        }
        guard let first = readings.first else {
            refreshSuggestions()
            onChange?()
            return
        }
        let before = typingContext
        let rawBeforeInsert = !isHostLagging ? target.documentContextBeforeInput : nil
        let resolvedLeft = leftContext ?? swipeLeftContext
        let previousSwiped = swipedWord
        let previousFinished = finishedWord
        let space = SwipeTyping.needsSpace(before: before)
        let capital = swipeCapital
        let word = swipeCased(first, capital: capital)
        let inserted = (space ? " " : "") + word
        if space { learning?.didFinish(word: AutocorrectEngine.currentToken(in: before), language: autocorrect.language.rawValue) }
        let taps = tokenTaps
        tokenTaps.removeAll()
        adaptiveTouch?.forget()
        // The swipe ends a word typed right before it, and shows the one before that stood.
        ownWordEnded(space ? AutocorrectEngine.currentToken(in: before) : nil, taps: taps, before: before)
        if let typingLog {
            let fields = [
                TypingLogField("inserted", .string(inserted)),
                TypingLogField("src", .string("swipe")),
            ] + swipeLMFields(
                leftContext: resolvedLeft,
                chosen: first,
                bigramPick: bigramPick,
                diagnostic: neuralDiagnostic
            )
            typingLog.edit("insert", fields)
        }
        let rendered = smartened(inserted)
        let renderedWord = space && rendered.first == " " ? String(rendered.dropFirst()) : rendered
        rememberTypingContext(before: before, inserted: rendered)
        withOwnEdit { target.insertText(rendered) }
        finishedWord = nil
        retroactiveRepair.clearTransient()
        lastSpaceAt = nil
        layerState.didInsert(inserted, field: field)
        if layerState.layer == .letters { shift.didType() }
        let repairModel = autocorrect.decoder?.model ?? autocorrect.contextModel ?? letterOdds
        let repairCandidates: [RetroactiveWordRepair.Candidate] = if autocorrect.typingLMReadsField,
            autocorrect.typingLM != nil, let repairModel, !scoredCandidates.isEmpty {
            SwipeNeuralBlend.repairCandidates(
                from: scoredCandidates, chosen: first, model: repairModel, rejected: retryRejected
            )
        } else {
            []
        }
        let chosenWeight = scoredCandidates.first { $0.text.lowercased() == first.lowercased() }?.lmWeight
            ?? scoredCandidates.first?.lmWeight ?? 1.45
        let newBefore = (before ?? "") + SmartPunctuation.plain(rendered)
        swipedWord = SwipedWord(
            inserted: inserted,
            word: word,
            before: newBefore,
            after: target.documentContextAfterInput,
            alternatives: swipeAlternatives(readings, capital: capital),
            rawWord: renderedWord,
            capital: capital,
            lmWeight: chosenWeight,
            repairCandidates: repairCandidates,
            at: lastKeyTouchAt ?? clock(),
            selectionEpoch: retroactiveRepair.selectionEpoch,
            document: target.documentIdentifier
        )
        if autocorrect.typingLMReadsField, autocorrect.typingLM != nil {
            let prior: FinishedWord? = if space, let previousSwiped, previousSwiped.before == before {
                finishedWord(from: previousSwiped, rawBeforeWordEnd: rawBeforeInsert)
            } else if !space {
                previousFinished
            } else {
                nil
            }
            if let prior, canRewriteFinishedWord(prior, plainToken: word, ending: "", before: newBefore) != nil {
                stageNeuralRepair(of: prior, next: word, ending: "")
            }
        }
        logState("typed")
        didEdit()
        typingLog?.context("swipe")
    }

    /// Puts another of the swipe's readings in its word's place; the word joins the others.
    func replaceSwipedWord(with text: String) {
        guard var swiped = swipedWord, let before = typingContext, before.hasSuffix(swiped.word) else {
            swipedWord = nil
            refreshSuggestions()
            return
        }
        typingLog?.edit("suggestion", [
            TypingLogField("slot", suggestions.firstIndex { $0.replacement == text }.map { .int($0) } ?? .null),
            TypingLogField("text", .string(text)),
            TypingLogField("deleted", .string(swiped.word)),
            TypingLogField("inserted", .string(text)),
            TypingLogField("candidates", TypingLogger.candidates(suggestions)),
        ])
        let prefix = String(before.dropLast(swiped.word.count))
        let rendered = smartened(text, after: .some(prefix.last))
        let replaced = prefix + SmartPunctuation.plain(rendered)
        rememberTypingContext(before: prefix, inserted: rendered)
        withOwnEdit {
            for _ in 0..<swiped.word.count {
                target.deleteBackward()
            }
            target.insertText(rendered)
        }
        swiped.inserted = String(swiped.inserted.dropLast(swiped.word.count)) + text
        swiped.alternatives = Array(([swiped.word] + swiped.alternatives.filter { $0 != text }).prefix(3))
        swiped.word = text
        swiped.rawWord = rendered
        swiped.repairCandidates = []
        swiped.before = replaced
        swiped.after = target.documentContextAfterInput
        swipedWord = swiped
        lastSpaceAt = nil
        didEdit()
        typingLog?.context("suggestion")
    }

    /// Right after a swipe, a tapped letter, digit, opening mark or symbol goes in after a
    /// space; punctuation in `attachesAfterWord` goes against the word.
    func spaceAfterSwipedWord(before text: String) {
        guard let swiped = swipedWord, let first = text.first,
              let before = typingContext, before.hasSuffix(swiped.word),
              !Self.attachesAfterWord(first, before: before) else { return }
        swipedWord = nil
        learning?.didFinish(word: AutocorrectEngine.currentToken(in: before), language: autocorrect.language.rawValue)
        typingLog?.edit("insert", [
            TypingLogField("inserted", .string(" ")),
            TypingLogField("src", .string("swipe_space")),
        ])
        let rawBeforeSpace = !isHostLagging ? target.documentContextBeforeInput : nil
        rememberTypingContext(before: before, inserted: " ")
        withOwnEdit { target.insertText(" ") }
        tokenTaps.removeAll()
        rememberFinishedSwipedWord(swiped, rawBeforeWordEnd: rawBeforeSpace)
        lastSpaceAt = nil
        if shift.state == .off { refreshAutoCapitalization() }
    }

    /// Promotes a just-swiped word followed by a space into `finishedWord` for retroactive neural
    /// repair once the next word completes. Leaves `finishedWord` nil when Smart context is off.
    func rememberFinishedSwipedWord(_ swiped: SwipedWord, rawBeforeWordEnd: String? = nil) {
        guard autocorrect.typingLMReadsField, autocorrect.typingLM != nil else {
            finishedWord = nil
            return
        }
        finishedWord = finishedWord(from: swiped, rawBeforeWordEnd: rawBeforeWordEnd)
    }

    private func finishedWord(from swiped: SwipedWord, rawBeforeWordEnd: String?) -> FinishedWord? {
        guard let beforeWord = swiped.before, beforeWord.hasSuffix(swiped.word),
              !swiped.word.isEmpty else { return nil }
        let before = beforeWord + " "
        let rawWord = swiped.rawWord.isEmpty ? swiped.word : swiped.rawWord
        let rawBefore: String
        if let rawBeforeWordEnd, rawBeforeWordEnd.hasSuffix(rawWord) {
            rawBefore = rawBeforeWordEnd + " "
        } else if let reported = target.documentContextBeforeInput, !isHostLagging,
                  reported.hasSuffix(rawWord + " ") {
            rawBefore = reported
        } else {
            rawBefore = String(beforeWord.dropLast(swiped.word.count)) + rawWord + " "
        }
        let previous = AutocorrectEngine.previousWord(beforeWord, token: swiped.word)
        let startsSentence = AutocorrectEngine.startsSentence(before: beforeWord, token: swiped.word)
        let typed = swiped.capital ? swiped.word : swiped.word.lowercased()
        return FinishedWord(
            text: swiped.word,
            typed: typed,
            before: before,
            rawBefore: rawBefore,
            rawWord: rawWord,
            previous: previous,
            startsSentence: startsSentence,
            after: swiped.after,
            document: swiped.document,
            selectionEpoch: swiped.selectionEpoch,
            at: swiped.at,
            taps: nil,
            space: nil,
            candidates: swiped.repairCandidates,
            isSwipe: true,
            swipeCapital: swiped.capital,
            swipeLmWeight: swiped.lmWeight
        )
    }

    /// Takes back what a swipe typed when it is still right before the cursor.
    func deleteSwipedWord(_ swiped: SwipedWord) -> Bool {
        guard let before = typingContext, before.hasSuffix(swiped.inserted) else { return false }
        typingLog?.edit("delete", [
            TypingLogField("deleted", .string(swiped.inserted)),
            TypingLogField("src", .string("swipe")),
        ])
        rememberShadowDelete(before: before, count: swiped.inserted.count)
        withOwnEdit {
            for _ in 0..<swiped.inserted.count {
                target.deleteBackward()
            }
        }
        swipeRetries.tookBack(swiped)
        tokenTaps.removeAll()
        lastSpaceAt = nil
        didEdit()
        return true
    }
}
