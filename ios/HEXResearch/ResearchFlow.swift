#if HEX_RESEARCH
import Foundation

/// Pure state behind the research app's setup checklist and training loop.
/// Nothing here reads Keychain, typing logs or the network, so unit tests cover it directly.
nonisolated enum ResearchFlow {
    /// Hex Research Keyboard, as far as iOS and the keyboard itself have told the app.
    enum Keyboard: Equatable, Sendable {
        /// iOS lists the installed keyboards and this one isn't among them.
        case notAdded
        /// Added, or iOS won't say, and the keyboard hasn't run with Full Access yet.
        case unconfirmed
        /// The keyboard ran and reported Full Access off.
        case fullAccessOff
        case ready

        init(added: Bool?, fullAccess: KeyboardFullAccess) {
            // iOS saying it isn't added wins over a Full Access report a removed keyboard left.
            switch (added, fullAccess) {
            case (false?, _): self = .notAdded
            case (_, .on): self = .ready
            case (_, .off): self = .fullAccessOff
            default: self = .unconfirmed
            }
        }

        var status: String {
            switch self {
            case .notAdded: "Not added"
            case .unconfirmed: "Not confirmed"
            case .fullAccessOff: "Full Access off"
            case .ready: "Ready"
            }
        }

        /// Only the keyboard can confirm Full Access, so it has to come up once in a text box.
        var needsTryBox: Bool { self == .unconfirmed || self == .fullAccessOff }
    }

    /// The setup checklist shows only what's missing; `.train` means the checklist is gone.
    enum Step: Equatable, Sendable { case keyboard, upload, train }

    static func step(keyboard: Keyboard, uploadConnected: Bool,
                     skippedKeyboard: Bool, skippedUpload: Bool) -> Step {
        if keyboard != .ready && !skippedKeyboard { return .keyboard }
        if !uploadConnected && !skippedUpload { return .upload }
        return .train
    }

    /// The saved upload receiver, without its token. The host comes from the saved,
    /// validated endpoint; the label is the one the user confirmed alongside it.
    struct Receiver: Equatable, Sendable {
        let host: String
        let label: String?
        var name: String { label ?? host }

        init?(endpoint: String, label: String?) {
            guard let host = URLComponents(string: endpoint)?.host, !host.isEmpty else { return nil }
            self.host = host
            self.label = label.flatMap { $0.isEmpty ? nil : $0 }
        }
    }

    /// The word Space or Return just committed, or nil while the word is still being typed.
    /// Leading whitespace (a keyboard's automatic space before a swipe) never commits.
    static func committedWord(_ input: String) -> String? {
        commitment(input)?.word
    }

    /// The committed word and what came in after its space: Hex's keyboard holds the space
    /// after a swiped word until the next swipe, so two swipes arrive as "quick brown", and
    /// "brown" is the next word's start, never dropped.
    static func commitment(_ input: String) -> (word: String, rest: String)? {
        let body = input.drop { $0.isWhitespace }
        guard let end = body.firstIndex(where: \.isWhitespace) else { return nil }
        return (String(body[..<end]), String(body[end...].drop { $0.isWhitespace }))
    }

    /// One round of prompts from one pack. Each committed word closes one attempt window.
    struct Round: Sendable {
        let pack: PromptDrill.Pack
        let split: PromptDrill.Split
        let prompts: [String]
        private(set) var attempts: [PromptDrill.Attempt] = []
        private(set) var wordStartMS: Double

        init(pack: PromptDrill.Pack, split: PromptDrill.Split, startMS: Double,
             order: ([String]) -> [String] = { $0.shuffled() }) {
            self.pack = pack
            self.split = split
            prompts = order(pack.words(split))
            wordStartMS = startMS
        }

        var target: String? { attempts.count < prompts.count ? prompts[attempts.count] : nil }
        var isFinished: Bool { attempts.count == prompts.count }
        /// The prompt being typed, 1-based, for "2 / 5".
        var position: Int { min(attempts.count + 1, prompts.count) }

        /// Records `word` against the current prompt. False when there's nothing to record.
        @discardableResult
        mutating func commit(_ word: String, vocabulary: PromptDrill.Vocabulary, at now: Double) -> Bool {
            guard let target, !word.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
            attempts.append(.init(targetIdx: vocabulary.index(target), committedIdx: vocabulary.index(word),
                                  startMS: wordStartMS, endMS: now))
            wordStartMS = now
            return true
        }
    }

    static func pack(_ id: String) -> PromptDrill.Pack {
        PromptDrill.packs.first { $0.id == id } ?? PromptDrill.packs[0]
    }

    /// Rounds sent today: a stored count only counts on the day it was stored.
    static func sentToday(storedDay: String, count: Int, today: String) -> Int {
        storedDay == today ? count : 0
    }

    static func day(_ date: Date = Date(), calendar: Calendar = .current) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    /// Persisted choices, in this app's own defaults (never the shared App Group).
    enum Key {
        static let skippedKeyboard = "research.skippedKeyboard"
        static let skippedUpload = "research.skippedUpload"
        static let split = "research.split"
        static let pack = "research.pack"
        static let sentDay = "research.sentDay"
        static let sentCount = "research.sentCount"
    }

    #if DEBUG
    /// UI tests start from a clean checklist (`--research-reset`) or skip the upload step.
    static func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments,
                                     defaults: UserDefaults = .standard) {
        if arguments.contains("--research-reset") {
            for key in [Key.skippedKeyboard, Key.skippedUpload, Key.split, Key.pack, Key.sentDay, Key.sentCount] {
                defaults.removeObject(forKey: key)
            }
        }
        if arguments.contains("--research-skip-upload") { defaults.set(true, forKey: Key.skippedUpload) }
    }
    #endif
}
#endif