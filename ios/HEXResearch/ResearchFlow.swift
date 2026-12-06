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

    /// An endless typing stream from one pack: the line being typed (a sentence, or a few
    /// words), and the next one waiting under it. Space or Return commits a word and moves
    /// on, from the last word of a line straight into the next line. Each committed word
    /// closes one attempt window, and finished words leave in small batches for upload.
    struct Stream: Sendable {
        /// Words per line for word packs: the current line and the next one make a 12-word window.
        static let wordsPerLine = 6
        /// A word pack's upload batch. Real iPhone drops run about 1.6 KB per tapped word.
        static let batchWords = 5
        /// The longest sentence sent as one batch; longer ones go in \`batchWords\` pieces.
        static let batchSentenceWords = 8

        let pack: PromptDrill.Pack
        let split: PromptDrill.Split
        /// The line being typed.
        private(set) var line: [String]
        /// The line after it, shown muted so the eye never hits a wall.
        private(set) var nextLine: [String]
        /// Lines finished so far; also the current line's number.
        private(set) var lineNumber = 0
        /// The word being typed, within \`line\`.
        private(set) var wordIndex = 0
        /// Whether each committed word of the current line matched its target.
        private(set) var lineMatches: [Bool] = []
        private(set) var attempts: [PromptDrill.Attempt] = []
        private(set) var matched = 0
        /// When the first character arrived, for words per minute.
        private(set) var firstInputMS: Double?
        private(set) var wordStartMS: Double
        /// Committed attempts not yet handed out in a batch, with the line each was typed on.
        private var unbatched: [(attempt: PromptDrill.Attempt, line: Int)] = []
        private var deck: Deck

        init(pack: PromptDrill.Pack, split: PromptDrill.Split, startMS: Double,
             seed: UInt64 = .random(in: .min ... .max), shuffle: Bool = true) {
            self.pack = pack
            self.split = split
            wordStartMS = startMS
            deck = Deck(pack.prompts(split), seed: seed, shuffle: shuffle)
            line = Self.line(&deck, sentences: pack.sentences)
            nextLine = Self.line(&deck, sentences: pack.sentences)
        }

        var target: String { line[wordIndex] }
        var words: Int { attempts.count }
        /// Share of committed words that matched the prompt, 0...1.
        var accuracy: Double? { attempts.isEmpty ? nil : Double(matched) / Double(attempts.count) }

        /// Words per minute from the first character to the last committed word.
        var wordsPerMinute: Int? {
            guard let firstInputMS, let last = attempts.last?.endMS, last - firstInputMS >= 1000 else { return nil }
            return Int((Double(attempts.count) / ((last - firstInputMS) / 60_000)).rounded())
        }

        /// The first keystroke starts the words-per-minute clock.
        mutating func noteInput(at now: Double) {
            if firstInputMS == nil { firstInputMS = now }
        }

        /// Records \`word\` against the current target and moves on. False when there's nothing to record.
        @discardableResult
        mutating func commit(_ word: String, vocabulary: PromptDrill.Vocabulary, at now: Double) -> Bool {
            guard !word.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
            let targetIdx = vocabulary.index(target), committedIdx = vocabulary.index(word)
            let attempt = PromptDrill.Attempt(targetIdx: targetIdx, committedIdx: committedIdx,
                                              startMS: wordStartMS, endMS: max(now, wordStartMS))
            attempts.append(attempt)
            unbatched.append((attempt, lineNumber))
            if targetIdx == committedIdx { matched += 1 }
            lineMatches.append(targetIdx == committedIdx)
            wordStartMS = attempt.endMS
            wordIndex += 1
            if wordIndex == line.count {
                line = nextLine
                nextLine = Self.line(&deck, sentences: pack.sentences)
                lineNumber += 1
                wordIndex = 0
                lineMatches = []
            }
            return true
        }

        /// The next finished batch to upload: a whole sentence once it's done (up to
        /// \`batchSentenceWords\`, else \`batchWords\` at a time), or \`batchWords\` words of a word pack.
        mutating func takeBatch() -> [PromptDrill.Attempt]? {
            guard let first = unbatched.first else { return nil }
            let count: Int
            if pack.sentences {
                guard first.line < lineNumber else { return nil }
                let sentence = unbatched.prefix { $0.line == first.line }.count
                count = sentence <= Self.batchSentenceWords ? sentence : Self.batchWords
            } else {
                guard unbatched.count >= Self.batchWords else { return nil }
                count = Self.batchWords
            }
            defer { unbatched.removeFirst(count) }
            return unbatched.prefix(count).map(\.attempt)
        }

        /// Everything not yet batched, when the session ends: a half-typed sentence still counts.
        mutating func takeRest() -> [[PromptDrill.Attempt]] {
            var batches: [[PromptDrill.Attempt]] = []
            while let batch = takeBatch() { batches.append(batch) }
            while !unbatched.isEmpty {
                let count = min(Self.batchWords, unbatched.count)
                batches.append(unbatched.prefix(count).map(\.attempt))
                unbatched.removeFirst(count)
            }
            return batches
        }

        private static func line(_ deck: inout Deck, sentences: Bool) -> [String] {
            sentences ? deck.next().split(separator: " ").map(String.init) : (0..<wordsPerLine).map { _ in deck.next() }
        }
    }

    /// Deals prompts in shuffled passes, so every prompt comes up before any repeats, and
    /// a new pass never starts with the prompt that just ended the last one.
    struct Deck: Sendable {
        private let items: [String]
        /// The rest of the current pass, next prompt last.
        private var order: [String] = []
        private var lastDealt: String?
        private var rng: SplitMix64
        private let shuffle: Bool

        init(_ items: [String], seed: UInt64, shuffle: Bool = true) {
            precondition(!items.isEmpty)
            self.items = items
            self.shuffle = shuffle
            rng = SplitMix64(seed: seed)
        }

        mutating func next() -> String {
            if order.isEmpty {
                order = shuffle ? items.shuffled(using: &rng) : items
                if order.count > 1, order.first == lastDealt { order.swapAt(0, order.count - 1) }
                order.reverse()
            }
            let next = order.removeLast()
            lastDealt = next
            return next
        }
    }

    /// A small seeded generator, so a stream's order is reproducible in tests.
    struct SplitMix64: RandomNumberGenerator, Sendable {
        private var state: UInt64
        init(seed: UInt64) { state = seed }
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
    }
    static func pack(_ id: String) -> PromptDrill.Pack {
        PromptDrill.packs.first { $0.id == id } ?? PromptDrill.packs[0]
    }

    /// Uploads sent today: a stored count only counts on the day it was stored.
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
        /// Send practice drills in the background while typing. Defaults on; only matters
        /// once a receiver is connected.
        static let autoSendDrills = "research.autoSendDrills"
    }

    #if DEBUG
    /// UI tests start from a clean checklist (`--research-reset`) or skip the upload step.
    static func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments,
                                     defaults: UserDefaults = .standard) {
        if arguments.contains("--research-reset") {
            for key in [Key.skippedKeyboard, Key.skippedUpload, Key.split, Key.pack, Key.sentDay, Key.sentCount,
                        Key.autoSendDrills] {
                defaults.removeObject(forKey: key)
            }
        }
        if arguments.contains("--research-skip-upload") { defaults.set(true, forKey: Key.skippedUpload) }
    }
    #endif
}
#endif