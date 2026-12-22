import Foundation
import UIKit

/// Settings › Labs › Words fix themselves as you type (off by default): the word being typed is
/// read again as a whole after every letter (`LiveWordDecoder`), and the field shows its likeliest
/// reading, so a slip puts itself right within the word instead of at space.
///
/// A letter whose reading only adds itself goes in as any other. One that changes what came
/// before takes back what differs and types the new letters, one edit to the field. What the
/// keys typed is kept: the strip's left slot offers it, delete after the word offers it again
/// (`offeringRevert`), and picking it teaches the keys as keeping a word always has. Delete
/// inside a word this changed leaves the rest of that word as the keys type it.
///
/// It reads only taps on letter keys in a text field that takes autocorrect, in a language with
/// a typing model, beside no second one (bilingual autocorrect), and never in Caps Lock or in
/// front of other letters.
@MainActor
extension FullKeyboardEngine {
    struct LiveWord {
        var decoder: LiveWordDecoder
        /// The letters the keys typed, and what the field shows for them.
        var typed: String
        var shown: String

        var isChanged: Bool { typed != shown }
    }

    struct LiveWords {
        var isOn = false
        var word: LiveWord?
        /// Delete was used in a word this changed: the rest of it types as it is.
        var isPaused = false
        /// How long the last letter's reading took, for typing logs and the typing gate.
        var decodeUs = 0
        fileprivate var odds: LiveWordOdds?
        fileprivate var keyboard: (keys: TypingDecoder.Keys, keyboard: LiveWordDecoder.Keyboard)?
        fileprivate var own: (key: [Int], words: TypingDecoder.UserWords)?
        /// The typing model asked for the odds of words' starts, with these keys' letters.
        fileprivate var asked: (model: ObjectIdentifier, letters: [UInt8])?
        /// Words never offered: letters on the way to one are left as typed.
        fileprivate var guarded: [[UInt8]] = []
    }

    /// Settings › Labs › Words fix themselves as you type was turned on or off.
    func setLiveWords(_ on: Bool) {
        guard liveWords.isOn != on else { return }
        liveWords = LiveWords()
        liveWords.isOn = on
        if !on { autocorrect.typingLM?.readWords(nil) }
    }

    // MARK: - A letter

    /// What typing the letter `text` changes before the cursor besides adding it: how many
    /// characters to take back and what goes in. Nil to type it as usual.
    func liveEdit(typing text: String, source: String?, before: String?) -> (delete: Int, insert: String)? {
        guard liveWords.isOn, text.count == 1, text.first?.isLetter == true else { return nil }
        let started = DispatchTime.now().uptimeNanoseconds
        defer { liveWords.decodeUs = Int((DispatchTime.now().uptimeNanoseconds - started) / 1_000) }
        let last = liveWords.word
        liveWords.word = nil
        guard source == "key", !liveWords.isPaused, allowsLiveWords, let left = typingLMLeftContext(before: before ?? "") else { return nil }
        let token = AutocorrectEngine.currentToken(in: before) ?? ""
        let taps = tokenTaps.compactMap { $0 }
        guard taps.count == tokenTaps.count, taps.count == token.count + 1, let tap = taps.last else { return nil }
        let neural = autocorrect.typingLMReadsField ? autocorrect.typingLM?.snapshot(leftContext: left)?.words : nil
        var word: LiveWord
        if let last, last.shown == token, !token.isEmpty, (last.decoder.context.neural == nil) == (neural == nil) {
            word = last
        } else {
            // A new word, one whose odds just came in, or one deleted into: read from its first tap.
            let typed = last?.shown == token ? last!.typed : token
            guard let decoder = liveDecoder(left: left, neural: neural) else { return nil }
            word = LiveWord(decoder: decoder, typed: "", shown: "")
            for (letter, tap) in zip(typed, taps) {
                guard word.add(letter, tap: tap) else { return nil }
            }
        }
        guard let letter = text.first, word.add(letter, tap: tap) else { return nil }
        word.shown = isGuarded(word) ? word.typed : word.spelled(word.decoder.reading)
        liveWords.word = word
        guard word.shown != token + text else { return nil }
        let kept = zip(word.shown, token).prefix { $0 == $1 }.count
        return (token.count - kept, String(word.shown.dropFirst(kept)))
    }

    /// Types a letter that changed the letters before it (`liveEdit`).
    func typeLiveEdit(_ edit: (delete: Int, insert: String), before: String?) {
        let prefix = String((before ?? "").dropLast(edit.delete))
        rememberTypingContext(before: prefix, inserted: edit.insert, replacing: before)
        withOwnEdit {
            for _ in 0..<edit.delete { target.deleteBackward() }
            target.insertText(edit.insert)
        }
    }

    /// The typing log's fields for a letter that went in as `edit`: the letters it took back,
    /// what the keys typed for the word so far, and how long reading it took.
    func liveLogFields(_ edit: (delete: Int, insert: String)?, before: String?) -> [TypingLogField] {
        guard let word = liveWords.word else { return [] }
        let took = TypingLogField("live_us", .int(liveWords.decodeUs))
        guard let edit else { return [took] }
        return [
            TypingLogField("deleted", .string(String((before ?? "").suffix(edit.delete)))),
            TypingLogField("typed", .string(word.typed)), took,
        ]
    }

    // MARK: - The word's end

    /// The word being finished as `token`, when what it shows isn't what the keys typed.
    func changedLiveWord(_ token: String?) -> LiveWord? {
        liveWords.word.flatMap { $0.isChanged && $0.shown == token ? $0 : nil }
    }

    /// What space puts in place of `word`: the likeliest whole word its taps read as, with what
    /// autocorrect makes of that word (an apostrophe, an accent, a capital). Never autocorrect's
    /// fix of the letters typed, which would swap a word that already shows right for another.
    /// Nil to leave it as it shows.
    func replacementOnSpace(of word: LiveWord, before: String) -> (original: String, replacement: String)? {
        let whole = word.spelled(word.decoder.finished(known: autocorrect.knowsAsTyped(word.typed)))
        let fix = autocorrect.replacementOnSpace(
            beforeInput: before.dropLast(word.shown.count) + whole, field: field, autocorrectionType: target.autocorrectionType
        )
        let final = fix?.replacement ?? whole
        return final == word.shown ? nil : (word.shown, final)
    }

    /// The word is over: what the keys typed can be taken back as any autocorrection.
    func liveWordEnded(_ word: LiveWord?, ending: String) {
        liveWords.word = nil
        liveWords.isPaused = false
        guard let word else { return }
        let language = autocorrect.language
        learning?.record(.autocorrected, typed: word.typed, final: word.shown, language: language.rawValue)
        recordCorrection(original: word.typed, corrected: word.shown, ending: ending, changes: [
            .init(from: word.typed, to: word.shown, language: language),
        ])
    }

    // MARK: - Taking it back

    /// Delete is about to take `before`'s last character.
    func liveWordWillDelete(before: String?) {
        guard let word = liveWords.word else { return }
        if word.isChanged, before?.last?.isLetter == true { liveWords.isPaused = true }
        // Unchanged, the letters left are read again with the next one.
        liveWords.word = nil
    }

    /// The strip with what the keys typed in the left slot, where that isn't what the word shows.
    func offeringTyped(_ suggestions: [KeyboardSuggestion]) -> [KeyboardSuggestion] {
        guard let word = changedLiveWord(AutocorrectEngine.currentToken(in: typingContext)) else { return suggestions }
        let typed = KeyboardSuggestion(displayText: "“\(word.typed)”", replacement: word.typed, kind: .keepLiteral)
        return [typed] + suggestions.filter { $0.kind != .keepLiteral && $0.replacement != word.typed }.prefix(2)
    }

    /// The strip's typed letters picked over the word shown: they go back in, as a word kept
    /// over an autocorrection. False for any other suggestion.
    func keepTypedWord(_ suggestion: KeyboardSuggestion) -> Bool {
        guard suggestion.kind == .keepLiteral, let before = textBefore,
              let word = changedLiveWord(AutocorrectEngine.currentToken(in: before)), suggestion.replacement == word.typed
        else { return false }
        liveWords.word = nil
        typingLog?.edit("autocorrect_undo", [
            TypingLogField("deleted", .string(word.shown)),
            TypingLogField("inserted", .string(word.typed + " ")),
            TypingLogField("src", .string("live_word")),
        ])
        learning?.record(.keptTyped, typed: word.shown, final: word.typed, language: autocorrect.language.rawValue)
        adaptiveTouch?.forget()
        autocorrect.suppressAndKeep(word.typed)
        rememberShadowDelete(before: before, count: word.shown.count)
        withOwnEdit {
            for _ in 0..<word.shown.count { target.deleteBackward() }
        }
        insertPicked(word.typed)
        return true
    }

    // MARK: - What it reads with

    private var allowsLiveWords: Bool {
        guard field.takesWords, layerState.layer == .letters, shift.state != .locked, autocorrect.isEnabled,
              target.autocorrectionType != .no, target.isSecureTextEntry != true, swipedWord == nil,
              (target.selectedText ?? "").isEmpty, autocorrect.workingPartner == nil else { return false }
        return target.documentContextAfterInput?.first.map { !$0.isLetter && !$0.isNumber } ?? true
    }

    private func liveDecoder(left: String, neural: TypingLMWordOdds?) -> LiveWordDecoder? {
        guard let decoder = autocorrect.decoder, let keys = autocorrect.decoderKeys,
              decoder.model.language == autocorrect.language.rawValue else { return nil }
        let model = decoder.model
        let own = autocorrect.liveOwnWords(model: model, cached: liveWords.own)
        liveWords.own = own
        let blocked = autocorrect.decoder?.neverSuggest.words ?? []
        if liveWords.odds?.model !== model || liveWords.odds?.blocked != blocked {
            liveWords.odds = .shared(model: model, blocked: blocked)
            liveWords.guarded = blocked.compactMap { model.encode(model.word($0)) }
            liveWords.keyboard = nil
            liveWords.asked = nil
        }
        if liveWords.keyboard?.keys != keys {
            guard let keyboard = LiveWordDecoder.Keyboard(keys, model: model) else { return nil }
            liveWords.keyboard = (keys, keyboard)
        }
        guard let odds = liveWords.odds, let keyboard = liveWords.keyboard?.keyboard else { return nil }
        if let typingLM = autocorrect.typingLM {
            let letters = keyboard.keys.map(\.letter)
            if liveWords.asked?.model != ObjectIdentifier(typingLM) || liveWords.asked?.letters != letters {
                liveWords.asked = (ObjectIdentifier(typingLM), letters)
                typingLM.readWords(.init(model: model, keyed: Set(letters), blocked: blocked))
            }
        }
        return LiveWordDecoder(
            context: .init(
                words: odds, pairs: odds.pairs(after: AutocorrectEngine.previousWord(left, token: "")), neural: neural, own: own.words
            ),
            keyboard: keyboard
        )
    }

    /// Whether `word` shows just what the keys typed: one of your own words or one you kept is
    /// never argued with, and neither is the way to a word Hex doesn't offer.
    private func isGuarded(_ word: LiveWord) -> Bool {
        let letters = word.decoder.typedLetters
        return word.decoder.context.own.index(of: letters) != nil || liveWords.guarded.contains { $0.starts(with: letters) }
    }
}

private extension FullKeyboardEngine.LiveWord {
    mutating func add(_ letter: Character, tap: CGPoint) -> Bool {
        guard let lower = letter.lowercased().first, let code = decoder.context.words.model.codes[lower],
              decoder.add(tap, letter: code) else { return false }
        typed.append(letter)
        shown = typed
        return true
    }

    /// `letters` with the capitals the keys typed.
    func spelled(_ letters: [UInt8]) -> String {
        let characters = decoder.context.words.model.characters
        return zip(letters, typed).reduce(into: "") { text, pair in
            let letter = String(characters[Int(pair.0)])
            text += pair.1.isUppercase ? letter.uppercased() : letter
        }
    }
}

extension AutocorrectEngine {
    /// Your own words, and what autocorrect leaves as typed (chat shorthand, words you kept),
    /// which no reading passes over. Rebuilt when any of them changed.
    func liveOwnWords(
        model: TypingDecoderModel, cached: (key: [Int], words: TypingDecoder.UserWords)?
    ) -> (key: [Int], words: TypingDecoder.UserWords) {
        syncUserWords()
        let key = [ObjectIdentifier(model).hashValue, ownWordsRevision, suppressedInSession.count, learning.rejected.count]
        if let cached, cached.key == key { return cached }
        let words = (decoder?.userWords.texts ?? []) + suppressedInSession + learning.rejected + Self.shorthandAllowlist
        return (key, TypingDecoder.UserWords(words, model: model))
    }
}
