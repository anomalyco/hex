import Foundation
import UIKit
import UniformTypeIdentifiers

/// How long unpinned clipboard clips stay in Settings › Labs › Keyboard › Clipboard history.
/// Pinned clips and recent dictations do not auto-expire on this timer.
nonisolated enum ClipboardRetention: String, CaseIterable, Codable, Sendable {
    case oneHour = "1h"
    case oneDay = "24h"
    case sevenDays = "7d"
    case forever = "forever"

    var interval: TimeInterval? {
        switch self {
        case .oneHour: 60 * 60
        case .oneDay: 24 * 60 * 60
        case .sevenDays: 7 * 24 * 60 * 60
        case .forever: nil
        }
    }

    var label: String {
        switch self {
        case .oneHour: String(localized: "1 hour")
        case .oneDay: String(localized: "24 hours")
        case .sevenDays: String(localized: "7 days")
        case .forever: String(localized: "Forever")
        }
    }
}

/// Filter pills across the top of the in-keyboard Clipboard history panel.
nonisolated enum ClipboardHistoryFilter: String, CaseIterable, Sendable {
    case all
    case pinned
    case links
    case dictations

    var label: String {
        switch self {
        case .all: String(localized: "All")
        case .pinned: String(localized: "Pinned")
        case .links: String(localized: "Links")
        case .dictations: String(localized: "Dictations")
        }
    }

    var emptyTitle: String {
        switch self {
        case .all: String(localized: "Nothing copied yet")
        case .pinned: String(localized: "Hold a clip to pin it")
        case .links: String(localized: "No links saved")
        case .dictations: String(localized: "No recent dictations")
        }
    }

    var emptySubtitle: String? {
        switch self {
        case .all: String(localized: "Copy text or dictate to see it here")
        case .pinned, .links, .dictations: nil
        }
    }
}

/// Scannable time-based section headers in `ClipboardPanelView`.
nonisolated enum ClipboardTimeBucket: String, CaseIterable, Equatable, Hashable, Sendable {
    case pinned
    case justNow
    case earlierToday
    case yesterday
    case older

    var title: String {
        switch self {
        case .pinned: String(localized: "Pinned")
        case .justNow: String(localized: "Just now")
        case .earlierToday: String(localized: "Earlier today")
        case .yesterday: String(localized: "Yesterday")
        case .older: String(localized: "Older")
        }
    }

    static let justNowWindow: TimeInterval = 5 * 60

    static func bucket(
        for date: Date,
        now: Date = Date(),
        calendar: Calendar = .autoupdatingCurrent
    ) -> ClipboardTimeBucket {
        let elapsed = now.timeIntervalSince(date)
        if calendar.isDate(date, inSameDayAs: now) {
            return elapsed < justNowWindow ? .justNow : .earlierToday
        }
        if let startOfToday = calendar.dateInterval(of: .day, for: now)?.start,
           let yesterdayStart = calendar.date(byAdding: .day, value: -1, to: startOfToday),
           date >= yesterdayStart, date < startOfToday {
            return .yesterday
        }
        return .older
    }
}

/// One local-only entry stored by Clipboard history.
nonisolated struct ClipboardEntry: Codable, Equatable, Identifiable, Sendable {
    enum Kind: String, Codable, Sendable {
        case clip
        case dictation
    }

    let id: UUID
    var text: String
    let kind: Kind
    var createdAt: Date
    var pinned: Bool
    var isURL: Bool
    var fromUniversalClipboard: Bool

    init(
        id: UUID = UUID(),
        text: String,
        kind: Kind,
        createdAt: Date = Date(),
        pinned: Bool = false,
        isURL: Bool? = nil,
        fromUniversalClipboard: Bool = false
    ) {
        self.id = id
        self.text = text
        self.kind = kind
        self.createdAt = createdAt
        self.pinned = pinned
        self.isURL = isURL ?? ClipboardCleaner.isHTTPURL(text)
        self.fromUniversalClipboard = fromUniversalClipboard
    }

    var hostDomain: String? {
        guard isURL else { return nil }
        return ClipboardCleaner.hostDomain(for: text)
    }

    /// Trimmed non-empty lines for compact 3-line card previews without mutating stored text.
    var previewText: String {
        text
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .prefix(5)
            .joined(separator: "\n")
    }
}

/// Grouped entries rendered under a muted header inside `ClipboardPanelView`.
nonisolated struct ClipboardSection: Equatable, Sendable {
    let bucket: ClipboardTimeBucket
    let entries: [ClipboardEntry]
}

/// Summary counters displayed in Settings › Labs › Keyboard › Clipboard history.
nonisolated struct ClipboardHistoryCounts: Equatable, Sendable {
    let unpinnedClips: Int
    let pinnedClips: Int
    let dictations: Int

    var totalClips: Int { unpinnedClips + pinnedClips }
    var isEmpty: Bool { totalClips == 0 && dictations == 0 }

    var summaryText: String {
        if totalClips == 0 && dictations == 0 {
            return String(localized: "Empty")
        }
        if totalClips == 0 {
            return dictations == 1
                ? String(localized: "1 dictation")
                : String(localized: "\(dictations) dictations")
        }
        let clipsPart = totalClips == 1
            ? String(localized: "1 clip")
            : String(localized: "\(totalClips) clips")
        if pinnedClips > 0 {
            return String(localized: "\(clipsPart) · \(pinnedClips) pinned")
        }
        return clipsPart
    }
}

/// Pure text cleanup, URL detection, tracking-parameter stripping, and truncation.
nonisolated enum ClipboardCleaner {
    static let maxCharacters = 16_384

    private static let globalTrackingParams: Set<String> = [
        "fbclid",
        "gclid",
        "dclid",
        "msclkid",
        "mc_cid",
        "mc_eid",
        "igshid",
        "igsh",
        "si",
        "ref_src",
        "ref_url",
    ]

    private static let twitterTrackingParams: Set<String> = ["s", "t"]

    private static func isTwitterHost(_ host: String) -> Bool {
        let lower = host.lowercased()
        return lower == "x.com" || lower.hasSuffix(".x.com")
            || lower == "twitter.com" || lower.hasSuffix(".twitter.com")
    }

    static func truncate(_ text: String, maxLength: Int = maxCharacters) -> String {
        guard text.count > maxLength else { return text }
        return String(text.prefix(maxLength))
    }

    /// True when trimmed text is a single clean HTTP(S) web address with a host.
    static func isHTTPURL(_ text: String) -> Bool {
        parsedHTTPComponents(from: text) != nil
    }

    static func hostDomain(for text: String) -> String? {
        guard let host = parsedHTTPComponents(from: text)?.host?.lowercased(), !host.isEmpty else {
            return nil
        }
        return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
    }

    private static func parsedHTTPComponents(from text: String) -> URLComponents? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              trimmed.rangeOfCharacter(from: .whitespacesAndNewlines) == nil,
              let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let host = components.host,
              !host.isEmpty,
              host.contains(".") else {
            return nil
        }
        return components
    }

    /// Paste clean: strips known tracking query parameters from HTTP(S) URLs without touching
    /// legitimate parameters (such as video IDs or search queries), or normalizes line endings and
    /// outer/trailing whitespace for plain text.
    static func cleanForPaste(_ text: String) -> String {
        if var components = parsedHTTPComponents(from: text) {
            let host = components.host ?? ""
            let isTwitter = isTwitterHost(host)
            if let queryItems = components.queryItems {
                let kept = queryItems.filter { item in
                    let name = item.name.lowercased()
                    if name.hasPrefix("utm_") { return false }
                    if globalTrackingParams.contains(name) { return false }
                    if isTwitter && twitterTrackingParams.contains(name) { return false }
                    return true
                }
                components.queryItems = kept.isEmpty ? nil : kept
            }
            return components.string ?? text.trimmingCharacters(in: .whitespacesAndNewlines)
        }

        let normalized = text
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .replacingOccurrences(of: "\u{2028}", with: "\n")
            .replacingOccurrences(of: "\u{2029}", with: "\n")
            .replacingOccurrences(of: "\u{00A0}", with: " ")

        let lines = normalized
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { line -> String in
                var end = line.endIndex
                while end > line.startIndex {
                    let prev = line.index(before: end)
                    if line[prev] == " " || line[prev] == "\t" {
                        end = prev
                    } else {
                        break
                    }
                }
                return String(line[..<end])
            }

        var collapsed: [String] = []
        collapsed.reserveCapacity(lines.count)
        var consecutiveBlanks = 0
        for line in lines {
            if line.isEmpty {
                consecutiveBlanks += 1
                if consecutiveBlanks <= 1 {
                    collapsed.append("")
                }
            } else {
                consecutiveBlanks = 0
                collapsed.append(line)
            }
        }
        return collapsed.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Compact relative timestamp label for card metadata lines.
    static func relativeTime(
        for date: Date,
        now: Date = Date(),
        calendar: Calendar = .autoupdatingCurrent
    ) -> String {
        let elapsed = max(0, now.timeIntervalSince(date))
        if elapsed < 60 {
            return String(localized: "now")
        }
        if elapsed < 3600 {
            let minutes = Int(elapsed / 60)
            return String(localized: "\(minutes)m")
        }
        if calendar.isDate(date, inSameDayAs: now) {
            let hours = max(1, Int(elapsed / 3600))
            return String(localized: "\(hours)h")
        }
        if let startOfToday = calendar.dateInterval(of: .day, for: now)?.start,
           let yesterdayStart = calendar.date(byAdding: .day, value: -1, to: startOfToday),
           date >= yesterdayStart, date < startOfToday {
            return String(localized: "Yesterday")
        }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}

/// Privacy rules checked BEFORE reading pasteboard payload contents or showing the panel.
nonisolated enum ClipboardPrivacy {
    private static let blockedExactTypes: Set<String> = [
        "org.nspasteboard.TransientType",
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.AutoGeneratedType",
        "com.agilebits.onepassword",
        "com.apple.password-manager",
    ]

    private static let blockedTypePrefixes: [String] = [
        "com.agilebits.onepassword.",
        "com.apple.password-manager.",
    ]

    private static let plainTextTypes: Set<String> = [
        UTType.utf8PlainText.identifier,
        UTType.plainText.identifier,
        UTType.text.identifier,
    ]

    private static let urlType = UTType.url.identifier
    private static let fileURLType = UTType.fileURL.identifier

    /// Checks pasteboard UTI metadata without touching `.string` or triggering iOS's paste banner.
    static func isAllowedPasteboardTypes(_ types: [String]) -> Bool {
        guard !types.isEmpty else { return false }
        for type in types {
            if blockedExactTypes.contains(type) { return false }
            if blockedTypePrefixes.contains(where: { type.hasPrefix($0) }) { return false }
        }
        let hasPlainText = types.contains(where: { plainTextTypes.contains($0) })
        let hasURL = types.contains(urlType)
        if types.contains(fileURLType) && !hasPlainText {
            return false
        }
        return hasPlainText || hasURL
    }

    /// True when the focused field holds passwords, logins, OTP codes, or payment card numbers.
    /// Clipboard capture stops and the panel/chip stay hidden in these fields.
    @MainActor
    static func isSensitiveField(
        isSecureTextEntry: Bool?,
        textContentType: UITextContentType?,
        keyboardType: UIKeyboardType? = nil,
        autocorrectionType: UITextAutocorrectionType? = nil
    ) -> Bool {
        if isSecureTextEntry == true { return true }
        guard let textContentType else { return false }
        if textContentType == .password
            || textContentType == .newPassword
            || textContentType == .oneTimeCode
            || textContentType == .creditCardNumber {
            return true
        }
        if KeyboardClipboardTracker.expectsLogin(textContentType: textContentType) {
            return true
        }
        if KeyboardClipboardTracker.expectsCode(
            textContentType: textContentType,
            keyboardType: keyboardType,
            autocorrectionType: autocorrectionType
        ) {
            return true
        }
        return false
    }

    /// Stricter check for password/secure fields specifically (hides Paste chip too when Lab is on).
    static func isPasswordField(
        isSecureTextEntry: Bool?,
        textContentType: UITextContentType?
    ) -> Bool {
        if isSecureTextEntry == true { return true }
        return textContentType == .password || textContentType == .newPassword
    }
}
