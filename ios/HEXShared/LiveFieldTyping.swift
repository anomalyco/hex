import UIKit

/// Settings › Dictation › Type as I speak: the live words typed into the field while the
/// keyboard records, their tail revised as the recogniser changes its mind, and taken back for
/// the dictation's own text when it stops, so that goes in exactly where and as it would without
/// them. It keeps exactly what it typed (`typed`) and touches the field only while the text
/// before the cursor still ends with it. Once it doesn't (the person or the app changed the
/// text, moved the cursor or selected something, or the app reports no text), it stops for this
/// dictation and leaves the field alone: the dictation then goes in at the cursor as without it.
/// One change is different: the app emptying the field while it ends with the words is a send
/// (`wasSent`), and the keyboard goes on listening as a fresh dictation.
@MainActor
final class LiveFieldTyping {
    private let target: KeyboardTextTarget
    /// The text before the cursor when it began: the field as the dictation goes in.
    let base: String?
    /// Exactly what it typed, the space it put before the words included.
    private(set) var typed = ""
    private(set) var stopped = false

    /// Fields it never types in: what goes in there is kept from view.
    static let privateContent: Set<UITextContentType> = [.password, .newPassword, .oneTimeCode, .creditCardNumber]

    /// Nil where it never types: secure, password, one-time code and card number fields, with
    /// text selected, or a field with text whose app reports none (nothing could be checked).
    init?(target: KeyboardTextTarget) {
        guard Self.types(in: target) else { return nil }
        self.target = target
        base = target.documentContextBeforeInput
    }

    /// Whether it would type in `target` as it is now (`init?(target:)`).
    static func types(in target: KeyboardTextTarget) -> Bool {
        mayType(secure: target.isSecureTextEntry, content: target.textContentType, selected: target.selectedText)
            && (target.documentContextBeforeInput != nil || !target.hasText)
    }

    /// Words typed in an earlier keyboard that hid before the dictation went in, resumed while
    /// the text before the cursor still ends with them (including when a long dictation exceeds
    /// the host's `documentContextBeforeInput` window), for `takeBack`.
    init?(resuming typed: String, in target: KeyboardTextTarget) {
        guard !typed.isEmpty, (target.selectedText ?? "").isEmpty, let before = target.documentContextBeforeInput else { return nil }
        let plainBefore = SmartPunctuation.plain(before)
        let plainTyped = SmartPunctuation.plain(typed)
        guard plainBefore.hasSuffix(plainTyped) || (!plainBefore.isEmpty && plainTyped.hasSuffix(plainBefore)) else {
            return nil
        }
        self.target = target
        base = before.count >= typed.count ? String(before.dropLast(typed.count)) : nil
        self.typed = typed
    }

    /// The app emptied the field while it still ended with the words (a chat's Send, or select
    /// all and delete): they went out as they were. An edit that leaves other text isn't one.
    var wasSent: Bool {
        guard !stopped, !typed.isEmpty, !target.hasText else { return false }
        return (target.documentContextBeforeInput ?? "").isEmpty && (target.documentContextAfterInput ?? "").isEmpty
    }

    static func mayType(secure: Bool?, content: UITextContentType?, selected: String?) -> Bool {
        secure != true && !(content.map(privateContent.contains) ?? false) && (selected ?? "").isEmpty
    }

    /// Types `words` in place of what it typed so far, removing only the part that changed.
    func show(_ words: String) {
        guard !stopped else { return }
        let next = TranscriptFormatter.insertionText(for: words, beforeContext: base, afterContext: nil)
        let old = Array(typed)
        let new = Array(next)
        var same = 0
        while same < min(old.count, new.count), old[same] == new[same] { same += 1 }
        let remove = old.count - same
        guard remove > 0 || same < new.count else { return }
        guard fieldEndsWithTyped(removing: remove) else {
            stopped = true
            return
        }
        deleteTail(old[same...], remainingTyped: String(old[..<same]))
        if same < new.count { target.insertText(String(new[same...])) }
        typed = next
    }

    /// Removes what it typed, while the field still ends with it, and stops. True when the
    /// field is as it was before the dictation (nothing typed, or all of it taken back).
    @discardableResult
    func takeBack() -> Bool {
        defer { stopped = true }
        guard !typed.isEmpty else { return true }
        guard !stopped, fieldEndsWithTyped(removing: nil) else { return false }
        let all = Array(typed)
        deleteTail(all[...], remainingTyped: "")
        typed = ""
        return true
    }

    /// Deletes `slice` from the end of `typed`, starting with one `deleteBackward()` per
    /// `Character` (UIKit's grapheme contract) and cleaning up any leftover scalar/UTF-16 halves
    /// when a host deletes multi-scalar emoji, skin tones, flags, or combining marks unit-by-unit.
    private func deleteTail(_ slice: ArraySlice<Character>, remainingTyped: String) {
        guard !slice.isEmpty else { return }
        let preBefore = target.documentContextBeforeInput
        for _ in slice {
            target.deleteBackward()
        }
        var extraBudget = slice.reduce(0) { $0 + max(0, $1.utf16.count - 1) }
        guard extraBudget > 0 else { return }
        let postBefore = target.documentContextBeforeInput
        // Only perform scalar cleanup when the proxy updates synchronously on deleteBackward().
        guard postBefore != preBefore else { return }
        let expected = SmartPunctuation.plain((base ?? "") + remainingTyped)
        while extraBudget > 0 {
            let current = SmartPunctuation.plain(target.documentContextBeforeInput ?? "")
            if expected.isEmpty {
                if current.isEmpty { break }
            } else if current.hasSuffix(expected) || (!current.isEmpty && expected.hasSuffix(current)) {
                break
            }
            target.deleteBackward()
            extraBudget -= 1
        }
    }

    /// Whether the text before the cursor still ends with what it typed (quotes as a host's
    /// smart punctuation leaves them), nothing selected. When `removing` is `nil` (`takeBack()`),
    /// a host whose `documentContextBeforeInput` window is shorter than a long paragraph still
    /// passes as long as its entire visible window matches the suffix of `typed`, preventing
    /// `KeyboardViewController` from doubling long dictations.
    private func fieldEndsWithTyped(removing remove: Int?) -> Bool {
        guard (target.selectedText ?? "").isEmpty else { return false }
        let reported = target.documentContextBeforeInput
        let before = SmartPunctuation.plain(reported ?? "")
        guard !typed.isEmpty else { return before == SmartPunctuation.plain(base ?? "") }
        guard reported != nil else { return false }
        let mine = SmartPunctuation.plain(typed)
        if before.hasSuffix(mine) { return true }
        guard !before.isEmpty, mine.hasSuffix(before) else { return false }
        if let remove { return before.count >= remove }
        return true
    }
}
