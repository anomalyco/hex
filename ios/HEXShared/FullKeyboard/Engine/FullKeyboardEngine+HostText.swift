import Foundation
import UIKit

/// The text field the keys type into. `UITextDocumentProxy` in the keyboard; a fake in tests.
@MainActor
protocol KeyboardTextTarget: AnyObject {
    var documentContextBeforeInput: String? { get }
    var documentContextAfterInput: String? { get }
    var hasText: Bool { get }
    var autocapitalizationType: UITextAutocapitalizationType? { get }
    var autocorrectionType: UITextAutocorrectionType? { get }
    var keyboardType: UIKeyboardType? { get }
    var returnKeyType: UIReturnKeyType? { get }
    var enablesReturnKeyAutomatically: Bool? { get }
    var keyboardAppearance: UIKeyboardAppearance? { get }
    var textContentType: UITextContentType? { get }
    var isSecureTextEntry: Bool? { get }
    var smartQuotesType: UITextSmartQuotesType? { get }
    var smartDashesType: UITextSmartDashesType? { get }
    var selectedText: String? { get }
    /// `UITextDocumentProxy.documentIdentifier`: the field, where UIKit names it.
    var documentIdentifier: UUID? { get }
    func insertText(_ text: String)
    func deleteBackward()
    func adjustTextPosition(byCharacterOffset offset: Int)
}

extension KeyboardTextTarget {
    var autocorrectionType: UITextAutocorrectionType? { .default }
    var enablesReturnKeyAutomatically: Bool? { false }
    var textContentType: UITextContentType? { nil }
    var isSecureTextEntry: Bool? { nil }
    var selectedText: String? { nil }
    var documentIdentifier: UUID? { nil }
    func adjustTextPosition(byCharacterOffset offset: Int) {}
}

@MainActor
final class DocumentProxyTextTarget: KeyboardTextTarget {
    let proxy: () -> UITextDocumentProxy?

    init(_ proxy: @escaping () -> UITextDocumentProxy?) {
        self.proxy = proxy
    }

    var documentContextBeforeInput: String? { proxy()?.documentContextBeforeInput }
    var hasText: Bool { proxy()?.hasText ?? false }
    var autocapitalizationType: UITextAutocapitalizationType? { proxy()?.autocapitalizationType }
    var autocorrectionType: UITextAutocorrectionType? { proxy()?.autocorrectionType }
    var keyboardType: UIKeyboardType? { proxy()?.keyboardType }
    var returnKeyType: UIReturnKeyType? { proxy()?.returnKeyType }
    var enablesReturnKeyAutomatically: Bool? { proxy()?.enablesReturnKeyAutomatically }
    var keyboardAppearance: UIKeyboardAppearance? { proxy()?.keyboardAppearance }
    var textContentType: UITextContentType? { proxy()?.textContentType ?? nil }
    var isSecureTextEntry: Bool? { proxy()?.isSecureTextEntry }
    var selectedText: String? { proxy()?.selectedText }
    var documentIdentifier: UUID? {
        guard let proxy = proxy() else { return nil }
        return TypingLogTraits.documentIdentifier(of: proxy)
    }
    func insertText(_ text: String) { proxy()?.insertText(text) }
    func deleteBackward() { proxy()?.deleteBackward() }
    func adjustTextPosition(byCharacterOffset offset: Int) { proxy()?.adjustTextPosition(byCharacterOffset: offset) }
}


/// Unified shadow tracker (`HostShadowText`) around Hex's own `insertText` and `deleteBackward`
/// calls. UIKit delivers `UIInputViewController.textDidChange` asynchronously after Hex's own
/// edits, and WebView / Spotlight proxies can lag behind by one or more edits (even reporting
/// `hasText == false` or `nil` right after the first character). `HostShadowText` distinguishes
/// Hex's own edit echoes (`isOwnEditEcho`) and lagging reports (`hostIsBehind` / `typingContext`)
/// from genuine external edits, selections, field clears, and cursor moves.
@MainActor
extension FullKeyboardEngine {
    /// How long Hex trusts `hostShadow` while a lagging proxy has not yet caught up to `expected`.
    static let typingContextLifetime: TimeInterval = 0.5

    /// Shadow record of Hex's most recent edit (`insertText` or `deleteBackward`).
    struct HostShadowText {
        /// What the host reported before Hex's edit went in.
        var reported: String?
        /// What Hex expects `textBefore` (`SmartPunctuation.plain`) to equal once caught up.
        var expected: String
        /// The last rendered character before the cursor (preserving curly quotes for `smartened`).
        var rawLast: Character?
        /// The text after the cursor when Hex's edit went in.
        var after: String?
        /// The host document identifier when Hex's edit went in.
        var document: UUID?
        /// Deadline past which a lagging host is no longer assumed to be catching up.
        var until: TimeInterval
        /// Whether `target.hasText` has been observed as `true` after this edit (distinguishes a
        /// lagging empty-field proxy whose `hasText` stays `false` from a field cleared on Send).
        var sawHasText: Bool
        /// Whether `textDidChange` already observed the caught-up `expected` text.
        var sawExpected = false
        /// What the field read before edits that rewrote letters mid-word, while the host may not
        /// have them yet: it can still report any of these, or one part deleted.
        var earlier: [String] = []
        /// Whether `didEdit()` has already refreshed auto-capitalization and suggestions for `expected`.
        var refreshedSuggestions = false

        /// Whether `text` is one of `earlier`, or one of them with some of what an edit takes
        /// back gone already.
        func isEarlier(_ text: String) -> Bool {
            earlier.contains { old in
                old.hasPrefix(text) && text.count >= zip(old, expected).prefix { $0 == $1 }.count
            }
        }
    }

    /// Runs a single- or multi-step `target` mutation while fencing synchronous re-entrant
    /// `textDidChange` callbacks so intermediate `deleteBackward` steps never look external.
    @discardableResult
    func withOwnEdit<T>(_ body: () -> T) -> T {
        ownEditDepth += 1
        defer { ownEditDepth -= 1 }
        return body()
    }

    /// Whether the host proxy is still behind Hex's most recent edit.
    var hostIsBehind: Bool {
        guard let shadow = hostShadow, !shadow.sawExpected, clock() <= shadow.until,
              (target.selectedText ?? "").isEmpty,
              target.documentContextAfterInput == shadow.after,
              shadow.document == nil || target.documentIdentifier == nil || target.documentIdentifier == shadow.document
        else { return false }
        if !target.hasText {
            // Honor `hostShadow` when `reported == nil` even if `hasText == false` (lagging
            // WKWebView / Spotlight empty-field proxies), while treating a field that already had
            // text and dropped back to `!hasText` (Send) as cleared.
            guard !shadow.sawHasText, shadow.reported == nil, !shadow.expected.isEmpty else {
                return false
            }
        }
        guard let reported = textBefore else { return !shadow.expected.isEmpty }
        if reported == shadow.expected { return false }
        if reported == shadow.reported || shadow.isEarlier(reported) { return true }
        let baseCount = shadow.reported?.count ?? 0
        if shadow.expected.count >= baseCount {
            return reported.count >= baseCount && shadow.expected.hasPrefix(reported)
        } else {
            return reported.count <= baseCount
                && (shadow.reported?.hasPrefix(reported) ?? false)
                && reported.hasPrefix(shadow.expected)
        }
    }

    /// Whether `target.documentContextBeforeInput` has not yet caught up to Hex's own recent edit.
    var isHostLagging: Bool {
        guard let shadow = hostShadow, clock() <= shadow.until else { return false }
        return textBefore != shadow.expected
    }

    /// Whether a `textDidChange()` notification is the host echoing (or still catching up to)
    /// Hex's own `insertText` / `deleteBackward`, rather than an external edit, selection, clear,
    /// or cursor movement.
    var isOwnEditEcho: Bool {
        if ownEditDepth > 0 || korean.isUpdating { return true }
        guard let shadow = hostShadow,
              (target.selectedText ?? "").isEmpty,
              target.documentContextAfterInput == shadow.after,
              shadow.document == nil || target.documentIdentifier == nil || target.documentIdentifier == shadow.document
        else { return false }
        if hostIsBehind { return true }
        guard clock() <= shadow.until || shadow.sawExpected else { return false }
        if shadow.expected.isEmpty {
            return !target.hasText || (textBefore ?? "").isEmpty
        }
        guard target.hasText else { return false }
        return (textBefore ?? "") == shadow.expected
    }

    /// The text before the cursor as word boundaries, suggestions, and casing read it: the host's,
    /// unless the proxy still lags Hex's recent edit, then what Hex wrote.
    var typingContext: String? {
        guard hostIsBehind, let shadow = hostShadow else { return textBefore }
        return shadow.expected
    }

    /// The character right before the cursor with curly quotes preserved: from `hostShadow` while
    /// the proxy lags `insertText`, else from `target.documentContextBeforeInput`.
    var rawLastCharacterBeforeCursor: Character? {
        if hostIsBehind, let shadow = hostShadow {
            return shadow.rawLast
        }
        return target.documentContextBeforeInput?.last
    }

    /// Records what Hex's own insert of `inserted` after `before` leaves before the cursor.
    /// `replacing`: the text before the cursor until now, where the edit takes some of it back
    /// mid-word (`typeLiveEdit`).
    func rememberTypingContext(before: String?, inserted: String, replacing: String? = nil) {
        let earlier = (hostIsBehind ? hostShadow?.earlier ?? [] : []) + (replacing.map { [$0] } ?? [])
        let plainInserted = SmartPunctuation.plain(inserted)
        let expected = (before ?? "") + plainInserted
        let rawLast: Character? = if !inserted.isEmpty {
            inserted.last
        } else if before == nil || before?.isEmpty == true {
            nil
        } else {
            rawLastCharacterBeforeCursor ?? before?.last
        }
        hostShadow = HostShadowText(
            reported: textBefore,
            expected: expected,
            rawLast: rawLast,
            after: target.documentContextAfterInput,
            document: target.documentIdentifier,
            until: clock() + Self.typingContextLifetime,
            sawHasText: false,
            earlier: earlier.suffix(8)
        )
    }

    /// Records what Hex's own `deleteBackward()` of `count` characters from `before` leaves.
    func rememberShadowDelete(before: String?, count: Int) {
        let current = before ?? ""
        let remaining = String(current.dropLast(min(current.count, max(0, count))))
        hostShadow = HostShadowText(
            reported: textBefore,
            expected: remaining,
            rawLast: remaining.last,
            after: target.documentContextAfterInput,
            document: target.documentIdentifier,
            until: clock() + Self.typingContextLifetime,
            sawHasText: false
        )
    }

    /// Marks that Hex's own edit and its synchronous `didEdit()` pass have completed.
    func noteOwnEditCompleted() {
        if target.hasText {
            hostShadow?.sawHasText = true
        }
        hostShadow?.after = target.documentContextAfterInput
        if let current = target.documentIdentifier {
            hostShadow?.document = current
        }
        hostShadow?.refreshedSuggestions = true
    }

    /// Clears shadow state when moving the cursor or handing control to an external path.
    func forgetTypingContext() {
        hostShadow = nil
    }

    /// Marks `hostShadow` settled once the host catches up, keeping it so duplicate UIKit
    /// `textDidChange()` notifications for the same edit remain recognized as echoes.
    func settleTypingContext() {
        guard hostShadow != nil, !hostIsBehind else { return }
        if target.hasText { hostShadow?.sawHasText = true }
        hostShadow?.sawExpected = true
    }

    // MARK: - Emoji shortcodes (Settings › Labs; EmojiShortcode)

    /// A closing ":" that finishes an emoji shortcode (":pizza") types the emoji instead of
    /// the colon, taking the whole token back. False when no shortcode ends here or the
    /// experiment is off (the keyboard leaves `emojiShortcode` nil).
    func typeEmojiShortcode(_ text: String) -> Bool {
        guard text == ":", let emojiShortcode,
              let replacement = emojiShortcode(typingContext ?? textBefore) else { return false }
        return replaceWithEmojiShortcode(replacement.emoji, token: replacement.token)
    }

    /// A shortcode chip's emoji in place of the token it named, when the host still shows it.
    @discardableResult
    func replaceEmojiShortcode(_ emoji: String, token: EmojiShortcode.Token) -> Bool {
        replaceWithEmojiShortcode(emoji, token: token.text)
    }

    /// Takes `token` (":name", as typed) back and types `emoji`, with no space or autocorrect
    /// around it. False when the host no longer shows the token, so the key types as usual.
    @discardableResult
    private func replaceWithEmojiShortcode(_ emoji: String, token: String) -> Bool {
        guard let before = textBefore, before.hasSuffix(token) else { return false }
        typingLog?.edit("delete", [
            TypingLogField("deleted", .string(token)),
            TypingLogField("src", .string("emoji_shortcode")),
        ])
        withOwnEdit {
            for _ in 0..<token.count {
                target.deleteBackward()
            }
        }
        insert(emoji, source: "emoji_shortcode")
        return true
    }
}