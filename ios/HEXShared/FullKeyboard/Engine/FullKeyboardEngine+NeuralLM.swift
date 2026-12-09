import UIKit

/// Settings › Labs › Smart context autocorrect in the keys (off by default): a neural typing
/// model reads the line before the word being typed (`TypingLMScoring`; in the keyboard,
/// `KeyboardNeuralLM`). The keys do two things with it, and without one type exactly as before.
///
/// - At every word boundary they hand it the text before the cursor (`syncTypingLM`), so the
///   next word's odds are ready before its first letter: at once after their own edit (a
///   space, a mark, a picked suggestion, a correction), and once the cursor has rested 40 ms
///   after the host moved it or the field or language changed. The decoder then reads those
///   odds for the word's candidates (`TypingDecoder+NeuralLM`). Nothing is handed over in a
///   field Learn how I type may not read either (a password, code, card, address or secure
///   field, or one that turns autocorrection off), and whatever was held is dropped there.
/// - When a word is finished and the one before it had other readings of its taps, or an
///   apostrophe its letters leave out, they ask the model which fits with the new word after
///   it (`stageNeuralRepair`). Its answer comes a moment later, and the word is changed only
///   if the field still reads exactly as it did (`applyNeuralRepair`): the same checks as
///   `RetroactiveWordRepair`'s own repair, the same one-tap undo, and never a word the taps
///   or the letters did not offer.
@MainActor
extension FullKeyboardEngine {
    /// What the keys keep for the model between events.
    struct NeuralTyping {
        /// The word before the one just finished, asked about once the keys' edit is in.
        var staged: NeuralRepairRequest?
        /// The cursor's epoch at the last boundary handed over: another means it was moved.
        var epoch: UInt64?
        var debounce: DispatchWorkItem?
        /// The model whose boundaries are watched for the strip, once told (`syncTypingLM`).
        var observedModel: (any TypingLMScoring)?
    }

    struct NeuralRepairRequest {
        /// One spelling the model is asked about, as it would go in.
        struct Candidate: Equatable {
            var text: String
            /// Nats the taps count against it; none for a spelling the same taps type.
            var touch: Double
            /// The model must prefer it by this much, with `touch` taken off.
            var margin: Double
        }

        var finished: FinishedWord
        /// The word after it, as it went in.
        var word: String
        var ending: String
        var candidates: [Candidate]
    }

    /// How sure the model must be, in nats of the whole clause's odds.
    enum NeuralRepairPolicy {
        /// Another word the taps could have meant.
        static let wordMargin = 5.5
        /// The same letters with an apostrophe or other accents.
        static let sameLettersMargin = 3.2
        /// How long the cursor rests before a boundary the host moved it to is handed over.
        static let debounce: TimeInterval = 0.04
    }

    /// Whether the model may read this field: a text field that takes autocorrect, with a
    /// typing model for its language to offer the words. Never a secure field, nor one Learn
    /// how I type keeps out of (`TypingJournal.allows`).
    var allowsTypingLM: Bool {
        autocorrect.isEnabled && target.isSecureTextEntry != true
            && TypingJournal.allows(field: field, target: target)
            && (autocorrect.decoder != nil || autocorrect.contextModel != nil)
    }

    /// Hands the model the boundary the cursor is at (`before`: the text before it as the
    /// strip reads it), or drops what it held where it may not read.
    func syncTypingLM(before: String?) {
        guard let model = autocorrect.typingLM else {
            if autocorrect.typingLMReadsField { autocorrect.typingLMReadsField = false }
            neuralTyping.observedModel?.setBoundaryObserver(nil)
            neuralTyping.observedModel = nil
            return
        }
        observeBoundaries(of: model)
        let reads = allowsTypingLM
        if reads != autocorrect.typingLMReadsField {
            autocorrect.typingLMReadsField = reads
            if !reads {
                neuralTyping.debounce?.cancel()
                neuralTyping.debounce = nil
                neuralTyping.staged = nil
                model.clearPrefetch()
            }
        }
        guard reads else { return }
        // A word under way is read against the text before it; between words, against all of
        // it. Inside something that is no word (a handle, a number, a path) nothing is asked.
        guard let left = typingLMLeftContext(before: (swipedWord != nil && !isSwiping) ? swipeLeftContext : (before ?? ""))
        else { return }
        let moved = neuralTyping.epoch != retroactiveRepair.selectionEpoch
        neuralTyping.epoch = retroactiveRepair.selectionEpoch
        neuralTyping.debounce?.cancel()
        neuralTyping.debounce = nil
        guard moved else { return model.prefetchBoundary(leftContext: left) }
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.autocorrect.typingLMReadsField else { return }
                self.neuralTyping.debounce = nil
                model.prefetchBoundary(leftContext: left)
            }
        }
        neuralTyping.debounce = work
        DispatchQueue.main.asyncAfter(deadline: .now() + NeuralRepairPolicy.debounce, execute: work)
    }

    /// The text a word typed after it is read against: what is on the cursor's line before
    /// the word under way, or all of it between words. Nil inside something that is no word
    /// (a handle, a number, a path) and at the start of a text or line, where nothing is asked.
    func typingLMLeftContext(before: String) -> String? {
        if let token = AutocorrectEngine.currentToken(in: before) {
            return String(before.dropLast(token.count))
        }
        guard before.last.map({ !$0.isLetter && !$0.isNumber }) ?? true else { return nil }
        return before
    }

    /// Tells `model` where to call when a boundary's odds are ready, once per model: the strip
    /// offers them then without waiting for the next key (`neuralBoundaryReady`).
    private func observeBoundaries(of model: any TypingLMScoring) {
        guard neuralTyping.observedModel !== model else { return }
        neuralTyping.observedModel?.setBoundaryObserver(nil)
        neuralTyping.observedModel = model
        model.setBoundaryObserver { [weak self] key in
            Task { @MainActor [weak self] in
                self?.neuralBoundaryReady(key)
            }
        }
    }

    /// The typing model worked out the odds for `key`, the text a word is read against.
    /// Offers them on the strip, without touching the text, only if nothing has moved since:
    /// the cursor is still at that same boundary (or inside the word after it), the field is
    /// one the model may read, and no swipe is under way. A strip already showing them
    /// publishes nothing (`refreshSuggestions`), so a late answer never flickers.
    func neuralBoundaryReady(_ key: String) {
        guard autocorrect.typingLMReadsField, autocorrect.isEnabled, !isSwiping, swipedWord == nil,
              let model = autocorrect.typingLM, let before = stripBefore,
              let left = typingLMLeftContext(before: before), TypingLMContext.key(left) == key,
              model.snapshot(leftContext: left)?.contextKey == key else { return }
        refreshSuggestions(neuralReady: true)
    }

    // MARK: - The word before, once the next one follows

    /// Notes `finished` (the word before the one being finished as `next`) for the model,
    /// when it is a real word with something to ask about: other readings of its own taps,
    /// or an apostrophe its letters leave out. `RetroactiveWordRepair`'s checks have passed,
    /// and none of its own fixes took the word.
    func stageNeuralRepair(of finished: FinishedWord, next: String, ending: String) {
        neuralTyping.staged = nil
        // The first word of a text or a line stays with the typing model, as it does going forward.
        guard autocorrect.typingLM != nil, autocorrect.typingLMReadsField, finished.text.count >= 2,
              !TypingLMContext.key(String(finished.before.dropLast(finished.text.count + 1))).isEmpty,
              let model = autocorrect.decoder?.model ?? autocorrect.contextModel,
              model.language == autocorrect.language.rawValue else { return }
        let activeWeight = finished.swipeLmWeight
            ?? (autocorrect.decoder?.parameters ?? TypingDecoder.Parameters.tuned(for: model.language)).lmWeight
        let perNat = 1 / max(0.01, activeWeight)
        var candidates: [NeuralRepairRequest.Candidate] = []
        func add(_ raw: String, touch: Double, margin: Double) {
            let cased = finished.isSwipe
                ? swipeCased(raw, capital: finished.swipeCapital)
                : AutocorrectEngine.matchCase(of: finished.text, onto: raw)
            guard let text = autocorrect.withoutAddedCapitals(cased, typed: finished.typed), text != finished.text,
                  !candidates.contains(where: { $0.text == text }),
                  !retroactiveRepair.isSuppressed(wrong: finished.text, right: text),
                  autocorrect.mayOffer(raw, after: finished.previous) else { return }
            candidates.append(.init(text: text, touch: touch, margin: margin))
        }
        let plain = TypingDecoder.withoutAccents(finished.text.lowercased())
        for candidate in finished.candidates {
            let candLower = candidate.word.lowercased()
            let sameLetters = TypingDecoder.withoutAccents(candLower) == plain
                || (finished.isSwipe && candLower.replacingOccurrences(of: "'", with: "") == plain)
            add(
                candidate.word, touch: perNat * max(0, candidate.deltaTouch),
                margin: sameLetters ? NeuralRepairPolicy.sameLettersMargin : NeuralRepairPolicy.wordMargin
            )
        }
        for alternate in autocorrect.apostropheAlternates(for: finished.text) {
            add(alternate, touch: 0, margin: NeuralRepairPolicy.sameLettersMargin)
        }
        // Only a real word is second-guessed: one nothing knows had its chance as it was typed.
        // And only by a real word after it: a slip there tells the model nothing.
        guard !candidates.isEmpty,
              model.index(of: finished.text.lowercased()) != nil || autocorrect.knowsAsTyped(finished.text),
              model.index(of: next.lowercased()) != nil || autocorrect.knowsAsTyped(next) else { return }
        if let partner = autocorrect.workingPartner, partner.knowsAsTyped(finished.text),
           autocorrect.languageLean(partner, before: finished.before + next) > 0 { return }
        neuralTyping.staged = NeuralRepairRequest(finished: finished, word: next, ending: ending, candidates: candidates)
    }

    /// Asks the model about the staged word, now that the keys' own edit is in the field.
    func startStagedNeuralRepair() {
        guard let request = neuralTyping.staged else { return }
        neuralTyping.staged = nil
        let finished = request.finished
        guard let model = autocorrect.typingLM, autocorrect.typingLMReadsField,
              retroactiveRepair.selectionEpoch == finished.selectionEpoch,
              typingContext == finished.before + request.word + request.ending else { return }
        let left = String(finished.before.dropLast(finished.text.count + 1))
        let started = typingLog != nil ? DispatchTime.now().uptimeNanoseconds : 0
        model.scoreClause(
            left: left, candidates: [finished.text] + request.candidates.map(\.text), right: request.word
        ) { [weak self] scores in
            guard let self, let scores, let choice = Self.neuralChoiceDetail(request, scores: scores) else { return }
            let elapsedMS: Double? = started != 0
                ? Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000_000
                : nil
            self.applyNeuralRepair(request, to: choice.text, lmDelta: choice.delta, lmMS: elapsedMS)
        }
    }

    /// The candidate the model prefers to the word as typed by its margin, the taps' count
    /// against it taken off; nil to leave the word.
    static func neuralChoice(_ request: NeuralRepairRequest, scores: [String: Double]) -> String? {
        neuralChoiceDetail(request, scores: scores)?.text
    }

    /// Chosen candidate plus raw neural clause `Δ log P` (`ln P(chosen) - ln P(typed)` in nats).
    static func neuralChoiceDetail(_ request: NeuralRepairRequest, scores: [String: Double]) -> (text: String, delta: Double)? {
        guard let literal = scores[request.finished.text] else { return nil }
        var best: (text: String, gain: Double, delta: Double)?
        for candidate in request.candidates {
            guard let score = scores[candidate.text] else { continue }
            let delta = score - literal
            let gain = delta - candidate.touch
            if gain >= candidate.margin, gain > best?.gain ?? -.infinity { best = (candidate.text, gain, delta) }
        }
        return best.map { ($0.text, $0.delta) }
    }

    /// Puts `replacement` in place of the word before the one just finished, if the field
    /// still reads exactly as when the model was asked: nothing typed, moved or selected
    /// since, within `RetroactiveWordRepair`'s five seconds. Delete or the strip takes it
    /// back at once, as its own repairs.
    func applyNeuralRepair(_ request: NeuralRepairRequest, to replacement: String, lmDelta: Double? = nil, lmMS: Double? = nil) {
        let finished = request.finished
        let word = request.word, ending = request.ending
        let before = finished.before + word
        guard autocorrect.typingLMReadsField, typingContext == before + ending,
              !retroactiveRepair.isSuppressed(wrong: finished.text, right: replacement),
              let verified = canRewriteFinishedWord(finished, plainToken: word, ending: ending, before: before, committed: ending),
              let raw = target.documentContextBeforeInput else { return }
        // The word just finished may have been corrected itself: its revert goes with this one's.
        let own = autocorrect.revertibleCorrection(before: before)
        let current = finishedWord
        let original = finished.text + " " + word
        let correctedPlain = replacement + " " + word
        let prefixPlain = String(before.dropLast(original.count))
        let renderedCorrectedFull = smartened(correctedPlain + ending, after: .some(verified.charBeforeSpan))
        let renderedRestoredFull = smartened(original + ending, after: .some(verified.charBeforeSpan))
        retroactiveRepair.clearTransient()
        if let typingLog {
            var fields = [
                TypingLogField("from", .string(finished.text)),
                TypingLogField("to", .string(replacement)),
                TypingLogField("deleted", .string(original)),
                TypingLogField("inserted", .string(correctedPlain + ending)),
                TypingLogField("revised", .strings([finished.text, replacement])),
                TypingLogField("src", .string("context_model")),
            ]
            if let lmMS { fields.append(TypingLogField("lm_ms", .number(lmMS, places: 2))) }
            if let lmDelta { fields.append(TypingLogField("lm_delta", .number(lmDelta, places: 2))) }
            fields += correctionFeatures(from: original, to: correctedPlain)
            typingLog.edit("autocorrect", fields)
        }
        replaceRetroactiveSpan(
            from: verified.oldRawSpan + raw.suffix(ending.count), to: renderedCorrectedFull,
            plainInserted: correctedPlain + ending, prefixPlain: prefixPlain,
            prefixCap: min(finished.text.count, replacement.count)
        )
        let language = autocorrect.language
        autocorrect.lastRevisionLanguage = language
        learning?.record(.autocorrected, typed: finished.text, final: replacement, language: language.rawValue)
        recordCorrection(
            original: finished.text + " " + (own?.original ?? word), corrected: correctedPlain, ending: ending,
            changes: [.init(from: finished.text, to: replacement, language: language, isRetroactiveRevision: true)] + (own?.changes ?? [])
        )
        let expectedBefore = prefixPlain + SmartPunctuation.plain(renderedCorrectedFull)
        let shouldHoldSpace = ending.isEmpty && textAfterSeparates
        if var swiped = swipedWord, ending.isEmpty {
            swiped.before = expectedBefore
            swiped.after = target.documentContextAfterInput
            swipedWord = swiped
        }
        retroactiveRepair.liveUndo = RetroactiveWordRepair.UndoUnit(
            wrong: finished.text, right: replacement, next: word,
            restoredPlain: original, correctedPlain: correctedPlain, ending: ending,
            renderedCorrectedFull: renderedCorrectedFull, renderedRestoredFull: renderedRestoredFull,
            prefixPlain: prefixPlain,
            expectedBefore: expectedBefore,
            restoredExpectedBefore: prefixPlain + SmartPunctuation.plain(renderedRestoredFull),
            charBeforeSpan: verified.charBeforeSpan, after: target.documentContextAfterInput,
            document: target.documentIdentifier, holdsSpace: shouldHoldSpace, language: language
        )
        // The word just finished is read again from the text as it stands, so the next word
        // may still revise it.
        if let current { rememberFinishedWord(typed: current.typed, taps: current.taps, space: current.space) }
        didEdit()
        if shouldHoldSpace { holdSpaceAfterWord() }
        typingLog?.context("autocorrect")
    }
}