import Foundation

/// What the bar's Undo can take back (Settings › Labs › Tools in the bar): what these keys typed,
/// a word at a time, what they deleted, a whole hold at a time, and what they pasted or dictated.
/// A keyboard can't reach the app's own undo. Kept in memory for the field being typed in, and
/// only while the tools are on.
struct KeyboardUndoStack {
    struct Step: Equatable {
        /// What stood before the cursor and went.
        var removed: String
        /// What went in, right before the cursor.
        var inserted: String
        /// The end of the text before both, so a step only applies where it was made.
        let anchor: String
        /// Later edits may still join it.
        var isOpen = true
    }

    private(set) var steps: [Step] = []
    /// The text before the cursor as the engine reads it, and as the app has it: with its curly
    /// quotes, so a deleted one comes back as it was.
    private var last: (plain: String, raw: String)?
    private static let limit = 40
    private static let anchorLength = 12

    /// A field with `text` before the cursor.
    mutating func start(_ text: String?, raw: String?) {
        steps = []
        note(text ?? "", raw)
    }

    /// The text before the cursor after an edit of the keys' own (`raw`: the app's, once it has
    /// the edit).
    mutating func edited(_ text: String?, raw: String?) {
        let now = text ?? ""
        guard let last else { return note(now, raw) }
        let before = last.plain
        guard now != before else { return }
        guard let kept = Self.kept(from: before, to: now) else {
            note(now, raw)
            return close()
        }
        note(now, raw ?? String(last.raw.prefix(kept.before).suffix(kept.now)) + now.suffix(now.count - kept.now))
        record(
            removed: String(last.raw.suffix(before.count - kept.before)),
            inserted: String(now.suffix(now.count - kept.now)),
            anchor: String(now.prefix(kept.now).suffix(Self.anchorLength))
        )
    }

    /// The host reports the text before the cursor: moved somewhere else, or changed there, the
    /// next edit starts its own step.
    mutating func hostReported(_ text: String?, raw: String?) {
        let now = text ?? ""
        let moved = now != last?.plain
        note(now, raw ?? (moved ? nil : last?.raw))
        if moved { close() }
    }

    private mutating func note(_ plain: String, _ raw: String?) {
        last = (plain, raw.flatMap { $0.count == plain.count ? $0 : nil } ?? plain)
    }

    /// Text that went in all at once around the keys (a paste, a dictation).
    mutating func inserted(_ text: String, after before: String?) {
        guard !text.isEmpty else { return }
        close()
        push(Step(removed: "", inserted: text, anchor: String((before ?? "").suffix(Self.anchorLength)), isOpen: false))
        note(SmartPunctuation.plain((before ?? "") + text), nil)
    }

    /// The step Undo would take back with `text` before the cursor.
    func next(before text: String?) -> Step? {
        guard let step = steps.last else { return nil }
        let expected = SmartPunctuation.plain(step.anchor + step.inserted)
        let now = SmartPunctuation.plain(text ?? "")
        if now.hasSuffix(expected) { return step }
        // The host shows only the end of a long insert.
        return !now.isEmpty && now.count < step.inserted.count && expected.hasSuffix(now) ? step : nil
    }

    mutating func tookBack(leaving text: String) {
        _ = steps.popLast()
        close()
        note(SmartPunctuation.plain(text), text)
    }

    private mutating func close() {
        guard !steps.isEmpty else { return }
        steps[steps.count - 1].isOpen = false
    }

    private mutating func push(_ step: Step) {
        steps.append(step)
        if steps.count > Self.limit { steps.removeFirst() }
    }

    private mutating func record(removed: String, inserted: String, anchor: String) {
        guard var top = steps.last, top.isOpen else {
            return push(Step(removed: removed, inserted: inserted, anchor: anchor))
        }
        if inserted.isEmpty {
            // A held delete is one step, however long.
            guard top.inserted.isEmpty else {
                return push(Step(removed: removed, inserted: "", anchor: anchor))
            }
            push(Step(removed: removed + steps.removeLast().removed, inserted: "", anchor: anchor))
            return
        }
        // Typing on after deleting part of the word: that was a slip, not a step.
        if top.inserted.isEmpty, removed.isEmpty, steps.count > 1, steps[steps.count - 2].isOpen {
            let word = steps[steps.count - 2]
            if !word.inserted.isEmpty, word.inserted.count > top.removed.count, word.inserted.hasSuffix(top.removed), !Self.startsWord(inserted, after: word.inserted) {
                steps.removeLast()
                steps[steps.count - 1].inserted = String(word.inserted.dropLast(top.removed.count)) + inserted
                steps[steps.count - 1].isOpen = true
                return
            }
        }
        guard !top.inserted.isEmpty, top.inserted.count >= removed.count, top.inserted.hasSuffix(removed),
              !(removed.isEmpty && Self.startsWord(inserted, after: top.inserted)) else {
            return push(Step(removed: removed, inserted: inserted, anchor: anchor))
        }
        // More of the word, or autocorrect's change to it.
        top.inserted = String(top.inserted.dropLast(removed.count)) + inserted
        steps[steps.count - 1] = top
    }

    private static func startsWord(_ text: String, after before: String) -> Bool {
        before.last?.isWhitespace == true && text.first?.isWhitespace == false
    }

    /// How much of the start of both texts is the same. Hosts give a window of the text, which may
    /// start later than it did: then `now`'s start is looked for in `before`. Nil when they
    /// share nothing, though both have text.
    private static func kept(from before: String, to now: String) -> (before: Int, now: Int)? {
        let shared = zip(before, now).prefix { $0 == $1 }.count
        if shared > 0 || before.isEmpty || now.isEmpty { return (shared, shared) }
        let start = now.prefix(24)
        // Too short to be a window: the edit changed it from its first letter.
        if start.count < 24, before.count < 24 { return (0, 0) }
        guard start.count == 24, let range = before.range(of: start) else {
            return before.count == 1 || now.count == 1 ? (0, 0) : nil
        }
        let rest = before[range.lowerBound...]
        let same = zip(rest, now).prefix { $0 == $1 }.count
        return (before.count - rest.count + same, same)
    }
}

@MainActor
extension FullKeyboardEngine {
    /// Takes `count` characters back and puts `text` in their place, as the bar's Undo: no
    /// autocorrect, and nothing learned from it.
    func takeBack(_ count: Int, putting text: String) {
        commitHangulComposition()
        let before = typingContext
        forgetTextAroundKeys()
        adaptiveTouch?.forget()
        tokenTaps.removeAll()
        lastSpaceAt = nil
        rememberTypingContext(before: String((before ?? "").dropLast(count)), inserted: text, replacing: before)
        withOwnEdit {
            for _ in 0..<count { target.deleteBackward() }
            if !text.isEmpty { target.insertText(text) }
        }
        didEdit()
    }
}
