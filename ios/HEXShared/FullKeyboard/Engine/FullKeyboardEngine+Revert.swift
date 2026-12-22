import UIKit

/// Delete after an autocorrection, as on Apple's keyboard (black box, iOS 27.2): delete takes
/// only the space or mark after the corrected words, and Apple's text view then shows what you
/// typed in a bubble with an undo arrow. A keyboard can't draw in the text, so the strip's left
/// slot offers it instead, highlighted with the same arrow (`KeyboardSuggestion.Kind.revert`);
/// tapping it puts back what you typed, without the space, and space after that keeps it. For a
/// retroactive `t-1` repair, both 1-tap Backspace and the strip's revert pill immediately restore
/// `w_{t-1}` while preserving `w_t` and suppressing re-flipping in the current session.
@MainActor
extension FullKeyboardEngine {
    /// `suggestions` with the revert in the left slot, in place of the word as it reads (which
    /// space keeps anyway), while the cursor is right after the latest autocorrection or
    /// retroactive `t-1` repair.
    func offeringRevert(_ suggestions: [KeyboardSuggestion]) -> [KeyboardSuggestion] {
        if let live = activeRetroactiveUndo {
            let revert = KeyboardSuggestion(displayText: live.restoredPlain, replacement: live.restoredPlain, kind: .revert)
            let others = suggestions.filter {
                $0.kind != .keepLiteral && $0.replacement.caseInsensitiveCompare(live.restoredPlain) != .orderedSame
            }
            return [revert] + others.prefix(2)
        }
        if !spacePending, let correction = autocorrect.revertibleCorrection(before: typingContext) {
            let revert = KeyboardSuggestion(displayText: correction.original, replacement: correction.original, kind: .revert)
            let others = suggestions.filter {
                $0.kind != .keepLiteral && $0.replacement.caseInsensitiveCompare(correction.original) != .orderedSame
            }
            return [revert] + others.prefix(2)
        }
        if let reapply = activeRetroactiveReapply {
            let chip = KeyboardSuggestion(displayText: reapply.correctedPlain, replacement: reapply.correctedPlain, kind: .secondary)
            let filtered = suggestions.filter {
                $0.replacement.caseInsensitiveCompare(reapply.correctedPlain) != .orderedSame
            }
            return Array(filtered.prefix(2)) + [chip]
        }
        return offeringTyped(suggestions)
    }

    /// The strip's revert: what you typed back in place of the latest autocorrection, without
    /// the space or mark delete took, as Apple's bubble puts it back; space then keeps it.
    /// For a live retroactive `t-1` repair, restores `w_{t-1}` while keeping `w_t` intact.
    func revertCorrection() {
        if undoRetroactiveRepairIfNeeded(fromStrip: true) {
            return
        }
        let before = typingContext
        guard let correction = autocorrect.revertibleCorrection(before: before) else {
            return refreshSuggestions()
        }
        retroactiveRepair.clearTransient()
        autocorrect.forgetCorrection()
        typingLog?.edit("autocorrect_undo", [
            TypingLogField("deleted", .string(correction.corrected)),
            TypingLogField("inserted", .string(correction.original)),
            TypingLogField("src", .string("strip")),
        ])
        let prefix = before.map { String($0.dropLast(correction.corrected.count)) }
        let rendered = smartened(correction.original, after: .some(prefix?.last))
        rememberTypingContext(before: prefix, inserted: rendered)
        tokenTaps.removeAll()
        finishedWord = nil
        adaptiveLearning?.undone(original: correction.original)
        withOwnEdit {
            for _ in 0..<correction.corrected.count {
                target.deleteBackward()
            }
            target.insertText(rendered)
        }
        for change in correction.changes {
            if change.isRetroactiveRevision {
                retroactiveRepair.suppress(wrong: change.from, right: change.to)
            } else {
                autocorrect.suppressAndKeep(change.from)
            }
            learning?.record(.undone, typed: change.to, final: change.from, language: change.language?.rawValue)
        }
        lastSpaceAt = nil
        didEdit()
        typingLog?.context("revert")
    }
}

extension AutocorrectEngine {
    /// The latest autocorrection, which the strip offers to revert while the cursor is right
    /// after it, as Apple's keyboard offers its bubble (black box, iOS 27.2): delete takes only
    /// the space or mark after it, and the cursor may come back to it later.
    struct AppliedCorrection: Equatable {
        /// One word the revert puts back as typed (`from`), and what autocorrect made it.
        struct Change: Equatable {
            let from: String
            let to: String
            /// The language the fix was made in, for what the keys learn from reverting it.
            var language: KeyboardLanguage? = nil
            /// True when `from -> to` was a context-dependent `t-1` repair (session-suppressed only).
            var isRetroactiveRevision = false
        }

        /// What you typed ("teh", "well see", "ofthe").
        let original: String
        /// What autocorrect put in its place, without the space or mark after it.
        let corrected: String
        /// The words in `original` that autocorrect changed; the revert keeps each as typed.
        let changes: [Change]
        /// The text before the cursor right after `corrected`.
        let anchor: String

        /// How much of the text before the cursor must read as `anchor`: hosts give a window of
        /// it, which may start elsewhere once the text is long.
        static let anchorTail = 64

        var prefixAnchor: String {
            anchor.hasSuffix(corrected) ? String(anchor.dropLast(corrected.count)) : ""
        }

        /// Whether the cursor is right after `corrected`, with the same text before it.
        func isAtEnd(of before: String?) -> Bool {
            guard let before, before.hasSuffix(corrected) else { return false }
            guard anchor.count >= Self.anchorTail, before.count >= Self.anchorTail else { return before == anchor }
            return before.suffix(Self.anchorTail) == anchor.suffix(Self.anchorTail)
        }

        /// The text in `before` that follows `prefixAnchor`, comparing up to `anchorTail`
        /// characters so long fields with sliding host windows still match; nil elsewhere.
        func suffixAfterPrefix(in before: String) -> Substring? {
            let prefix = prefixAnchor
            if prefix.count < Self.anchorTail {
                guard before.hasPrefix(prefix) else { return nil }
                return before.dropFirst(prefix.count)
            }
            let tail = prefix.suffix(Self.anchorTail)
            guard let range = before.range(of: tail, options: .backwards) else { return nil }
            return before[range.upperBound...]
        }
    }
}
