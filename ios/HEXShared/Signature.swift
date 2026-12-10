import Foundation

/// Labs › Signature: the one line added to the end of a dictation before it goes in, kept in
/// the shared App Group so in-keyboard dictation reads it too. Off by default. While it is on,
/// the app's dictations and the keyboard's are signed as `Signature.append` says, matching
/// desktop's and Android's.
nonisolated struct SignatureSettings {
    static let enabledKey = "experiments.signature"
    static let textKey = "experiments.signatureText"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = UserDefaults(suiteName: KeyboardBridge.appGroup)) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// The saved line, trimmed. Never saved, or saved invalid, it reads as
    /// `Signature.defaultText`; saved empty, it stays empty and appends nothing.
    var signedText: String {
        get {
            guard let saved = defaults?.string(forKey: Self.textKey) else { return Signature.defaultText }
            let trimmed = saved.trimmingCharacters(in: .whitespacesAndNewlines)
            guard Signature.textProblem(trimmed) == nil else { return Signature.defaultText }
            return trimmed
        }
        nonmutating set { defaults?.set(newValue, forKey: Self.textKey) }
    }

    /// `text` signed the way the lab says, or unchanged when the lab appends nothing.
    func signed(_ text: String) -> String {
        Signature.append(text, signature: signedText, enabled: isEnabled) ?? text
    }

    /// Whether `text` already carries the signature, as the lab would add it.
    func isSigned(_ text: String) -> Bool {
        isEnabled && Signature.isSigned(text, signature: signedText)
    }
}

/// Labs › Signature's text rules, the same as desktop's `dictation::signature` and Android's
/// `Signature`: one line of at most 200 characters, appended once, on a line of its own.
nonisolated enum Signature {
    /// The signature a new install starts with.
    static let defaultText = "Sent from Hex"

    /// The longest signature a person may save, in characters.
    static let maxCharacters = 200

    /// Why a saved signature is refused, if it is. Empty is allowed and appends nothing.
    enum Problem: Equatable {
        case line
        case length
    }

    /// The text with `signature` on its own line at the end, or nil when there is nothing to
    /// append: the lab is off, the text is empty after trimming, the signature is empty after
    /// trimming, or the text already ends with it on a line of its own. The saved signature is
    /// trimmed, so its own edges never add blank lines.
    static func append(_ text: String, signature: String, enabled: Bool) -> String? {
        guard enabled, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        let line = signature.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !line.isEmpty, !isSigned(text, signature: line) else { return nil }
        return "\(text)\n\(line)"
    }

    /// Whether the text already carries the signature as a line of its own: it is only the
    /// signature, or the signature follows a line break with nothing but spaces or tabs in
    /// between. A signature that merely ends a line of prose, such as "Hex" in "I love Hex",
    /// does not make the line signed.
    static func isSigned(_ text: String, signature: String) -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let line = signature.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !line.isEmpty else { return false }
        if trimmed == line { return true }
        guard trimmed.hasSuffix(line) else { return false }
        let before = trimmed.dropLast(line.count)
            .reversed()
            .drop { $0 == " " || $0 == "\t" }
            .first
        return before?.isNewline ?? false
    }

    /// Why a saved signature is refused, if it is: it is one line of at most
    /// `maxCharacters` characters. Empty is allowed and appends nothing.
    static func textProblem(_ text: String) -> Problem? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.unicodeScalars.contains(where: splitsALine) { return .line }
        if trimmed.unicodeScalars.count > maxCharacters { return .length }
        return nil
    }

    /// A character that breaks or controls a line: every control character (a line break, a
    /// tab, NEL, and the rest) plus the Unicode line and paragraph separators.
    private static func splitsALine(_ scalar: Unicode.Scalar) -> Bool {
        CharacterSet.controlCharacters.contains(scalar)
            || scalar == "\u{2028}"
            || scalar == "\u{2029}"
    }
}
