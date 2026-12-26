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

    // MARK: Word alignment

    /// How a line's target words were typed: a minimum-cost alignment of the typed words
    /// against the targets (Needleman–Wunsch over words), so one skipped, split or stray
    /// word never shifts every word after it onto the wrong target.
    struct Alignment: Equatable, Sendable {
        enum Target: Equatable, Sendable {
            /// Typed as one word: a match, or a typo or autocorrect miss. Kept: misses are
            /// the most useful thing a drill records.
            case typed(Int)
            /// Never typed; the words around it still line up.
            case skipped
            /// Typed in two pieces across a stray space ("ad dress"): left out.
            case split(Int, Int)
            /// Run together with a neighbor (a missed space): left out.
            case joined(Int)
            /// Not reached yet, while the line is still being typed.
            case pending
        }
        var targets: [Target]
        /// The target each typed word stands for one-to-one; nil for a stray, split or joined word.
        var typed: [Int?]

        /// Whether typed word `index` is the one that reached the last target.
        func reachesEnd(with index: Int) -> Bool {
            switch targets.last {
            case .typed(let i)?, .joined(let i)?: i == index
            case .split(_, let i)?: i == index
            default: false
            }
        }
    }

    /// Skipping a target or typing a stray word costs this much; a substitution costs
    /// twice its dissimilarity (0 for a match, 2 for nothing in common).
    static let gapCost = 1.0
    /// A stray word costs a hair more than a gap, so a tie goes to pairing the word with a
    /// target: a half-typed "co" after a skipped word lines up with "coffee".
    static let strayCost = gapCost + 0.001
    /// Two pieces (or two targets run together) this similar to their whole count as one word.
    static let pieceSimilarity = 0.75

    /// Aligns `typed` against `target`. `partial` leaves targets after the last typed word
    /// pending rather than skipped; `lastIsPrefix` compares a still-open last word with the
    /// start of each target, so "co" already lines up with "coffee".
    static func align(typed: [String], target: [String], partial: Bool = false,
                      lastIsPrefix: Bool = false) -> Alignment {
        enum Move { case none, pair, skip, stray, split, join }
        let a = typed.map(normalized), b = target.map(normalized)
        let n = a.count, m = b.count
        var cost = Array(repeating: Array(repeating: Double.infinity, count: m + 1), count: n + 1)
        var move = Array(repeating: Array(repeating: Move.none, count: m + 1), count: n + 1)
        cost[0][0] = 0
        for i in 0...n {
            for j in 0...m where i > 0 || j > 0 {
                var best = Double.infinity, chosen = Move.none
                func consider(_ value: Double, _ candidate: Move) {
                    if value < best - 1e-9 { best = value; chosen = candidate }
                }
                if i > 0, j > 0 {
                    let open = lastIsPrefix && i == n
                    consider(cost[i - 1][j - 1] + 2 * (1 - similarity(a[i - 1], b[j - 1], prefix: open)), .pair)
                }
                if j > 0 { consider(cost[i][j - 1] + gapCost, .skip) }
                if i > 0 { consider(cost[i - 1][j] + strayCost, .stray) }
                if i > 1, j > 0 {
                    let s = similarity(a[i - 2] + a[i - 1], b[j - 1])
                    if s >= pieceSimilarity { consider(cost[i - 2][j - 1] + gapCost + 2 * (1 - s), .split) }
                }
                if i > 0, j > 1 {
                    let s = similarity(a[i - 1], b[j - 2] + b[j - 1])
                    if s >= pieceSimilarity { consider(cost[i - 1][j - 2] + gapCost + 2 * (1 - s), .join) }
                }
                cost[i][j] = best
                move[i][j] = chosen
            }
        }
        var end = m
        if partial {
            // The cheapest place the typed words reach; nothing after it counts as skipped.
            end = 0
            for j in 0...m where cost[n][j] < cost[n][end] - 1e-9 { end = j }
        }
        var targets = Array(repeating: Alignment.Target.pending, count: m)
        var pairs = Array<Int?>(repeating: nil, count: n)
        var i = n, j = end
        while i > 0 || j > 0 {
            switch move[i][j] {
            case .pair:
                targets[j - 1] = .typed(i - 1)
                pairs[i - 1] = j - 1
                i -= 1; j -= 1
            case .skip:
                targets[j - 1] = .skipped
                j -= 1
            case .stray:
                i -= 1
            case .split:
                targets[j - 1] = .split(i - 2, i - 1)
                i -= 2; j -= 1
            case .join:
                targets[j - 2] = .joined(i - 1)
                targets[j - 1] = .joined(i - 1)
                i -= 1; j -= 2
            case .none:
                i = 0; j = 0
            }
        }
        return Alignment(targets: targets, typed: pairs)
    }

    /// A word as alignment compares it: lowercased, without punctuation around it.
    static func normalized(_ word: String) -> String {
        word.lowercased().trimmingCharacters(in: .punctuationCharacters.union(.symbols).union(.whitespacesAndNewlines))
    }

    /// 1 for the same word, 0 for nothing in common: one minus the optimal string alignment
    /// distance (a swapped pair of letters is one edit) over the longer length.
    static func similarity(_ typed: String, _ target: String, prefix: Bool = false) -> Double {
        let x = Array(typed)
        var y = Array(target)
        if prefix, x.count < y.count { y = Array(y.prefix(x.count)) }
        let longest = max(x.count, y.count)
        guard longest > 0 else { return 1 }
        guard !x.isEmpty, !y.isEmpty else { return 0 }
        var d = Array(repeating: Array(repeating: 0, count: y.count + 1), count: x.count + 1)
        for i in 0...x.count { d[i][0] = i }
        for j in 0...y.count { d[0][j] = j }
        for i in 1...x.count {
            for j in 1...y.count {
                let change = x[i - 1] == y[j - 1] ? 0 : 1
                d[i][j] = min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + change)
                if i > 1, j > 1, x[i - 1] == y[j - 2], x[i - 2] == y[j - 1] {
                    d[i][j] = min(d[i][j], d[i - 2][j - 2] + 1)
                }
            }
        }
        return 1 - Double(d[x.count][y.count]) / Double(longest)
    }

    // MARK: Line input

    /// The text field's words with the time window each was typed in. The whole line stays
    /// in one field, so Backspace crosses spaces and the keyboard keeps its multi-word
    /// context; this follows every edit and keeps each word's window: from the end of the
    /// word before it to the moment a space (or Return) followed it.
    struct LineInput: Equatable, Sendable {
        struct Token: Equatable, Sendable {
            var text: String
            var startMS: Double
            var endMS: Double
            /// Whitespace follows it: finished, until Backspace reopens it.
            var committed: Bool
            /// Edited behind the cursor, or typed right after such an edit: its window holds
            /// touches that aren't its own, so it never uploads.
            var excluded = false
        }

        private(set) var tokens: [Token]
        /// Where the first word's window starts.
        let startMS: Double
        /// A newline is in the field: Return finished the line.
        private(set) var returned = false
        /// The next new word at the end inherits an edit made behind the cursor.
        private var tainted = false

        init(startMS: Double, carrying tokens: [Token] = []) {
            self.startMS = startMS
            self.tokens = tokens
        }

        /// What the field shows for these words: single spaces, and a trailing one after a finished word.
        var text: String {
            guard let last = tokens.last else { return "" }
            return tokens.map(\.text).joined(separator: " ") + (last.committed ? " " : "")
        }

        mutating func update(_ text: String, at now: Double) {
            let words = text.split(whereSeparator: \.isWhitespace).map(String.init)
            let trailing = text.last?.isWhitespace ?? false
            returned = text.contains(where: \.isNewline)
            func committed(_ i: Int) -> Bool { i < words.count - 1 || trailing }
            let old = tokens
            var prefix = 0
            while prefix < min(old.count, words.count), old[prefix].text == words[prefix] { prefix += 1 }
            var suffix = 0
            while suffix < min(old.count, words.count) - prefix,
                  old[old.count - 1 - suffix].text == words[words.count - 1 - suffix] { suffix += 1 }

            var next: [Token] = []
            for i in 0..<prefix {
                var token = old[i]
                let nowCommitted = committed(i)
                if nowCommitted != token.committed {
                    // A space ends the word now. When the next word arrived with it (Hex holds a
                    // swiped word's space until the next swipe), it ended at its last edit.
                    let nextArrived = i == old.count - 1 && words.count > i + 1
                    if !nowCommitted || !nextArrived { token.endMS = max(now, token.startMS) }
                    token.committed = nowCommitted
                }
                next.append(token)
            }
            if suffix > 0 {
                // Words changed in the middle with words after them intact: the cursor moved back.
                let anchor = next.last?.endMS ?? startMS
                for i in prefix..<(words.count - suffix) {
                    next.append(Token(text: words[i], startMS: anchor, endMS: anchor, committed: committed(i), excluded: true))
                }
                for k in 0..<suffix {
                    var token = old[old.count - suffix + k]
                    token.committed = committed(words.count - suffix + k)
                    next.append(token)
                }
                // That edit's touches land in whichever word is typed at the end next.
                if let last = next.indices.last, !next[last].committed { next[last].excluded = true } else { tainted = true }
            } else {
                for i in prefix..<words.count {
                    if i < old.count {
                        // The word at the end changed: letters, Backspace, or a correction.
                        var token = old[i]
                        token.text = words[i]
                        token.endMS = max(now, token.startMS)
                        token.committed = committed(i)
                        next.append(token)
                    } else {
                        let start = next.last?.endMS ?? startMS
                        next.append(Token(text: words[i], startMS: start, endMS: max(now, start),
                                          committed: committed(i), excluded: tainted))
                        tainted = false
                    }
                }
            }
            tokens = next
        }
    }

    /// An endless typing stream from one pack: the line being typed (a sentence, or a few
    /// words) and the next one waiting under it. The whole line is typed into one field;
    /// Space after its last word, or Return, finishes it and the next line takes its place.
    /// Each finished line is aligned word by word and leaves as one upload batch.
    struct Stream: Sendable {
        /// Words per line for word packs: the current line and the next one make a 12-word window.
        static let wordsPerLine = 6
        /// The most words in one upload batch; `DrillBatch` halves further to fit the envelope.
        static let batchWords = 10

        /// How a word of the current line shows while typing.
        enum WordState: Equatable, Sendable { case matched, missed, skipped, active, waiting }

        let pack: PromptDrill.Pack
        let split: PromptDrill.Split
        /// The line being typed.
        private(set) var line: [String]
        /// The line after it, shown muted so the eye never hits a wall.
        private(set) var nextLine: [String]
        /// Lines finished so far; also the current line's number.
        private(set) var lineNumber = 0
        /// The field's words, with their timing.
        private(set) var input: LineInput
        /// Words kept from finished lines, in typing order.
        private(set) var attempts: [PromptDrill.Attempt] = []
        private(set) var matched = 0
        /// When the first character arrived, for words per minute.
        private(set) var firstInputMS: Double?
        /// Finished lines' attempts not yet handed out for upload.
        private var unbatched: [[PromptDrill.Attempt]] = []
        private var deck: Deck

        init(pack: PromptDrill.Pack, split: PromptDrill.Split, startMS: Double,
             seed: UInt64 = .random(in: .min ... .max), shuffle: Bool = true) {
            self.pack = pack
            self.split = split
            input = LineInput(startMS: startMS)
            deck = Deck(pack.prompts(split), seed: seed, shuffle: shuffle)
            line = Self.line(&deck, sentences: pack.sentences)
            nextLine = Self.line(&deck, sentences: pack.sentences)
        }

        /// The current line as typed so far; a half-typed last word lines up by its start.
        var live: Alignment {
            ResearchFlow.align(typed: input.tokens.map(\.text), target: line, partial: true,
                               lastIsPrefix: input.tokens.last.map { !$0.committed } ?? false)
        }

        func wordStates() -> [WordState] {
            let tokens = input.tokens
            let open = tokens.last.map { !$0.committed } ?? false
            var states = Array(repeating: WordState.waiting, count: line.count)
            var active: Int?
            var reached = -1
            for (j, target) in live.targets.enumerated() {
                switch target {
                case .typed(let i):
                    reached = j
                    if open && i == tokens.count - 1 {
                        states[j] = .active
                        active = j
                    } else {
                        states[j] = tokens[i].text == line[j] ? .matched : .missed
                    }
                case .skipped: states[j] = .skipped
                case .split, .joined:
                    reached = j
                    states[j] = .missed
                case .pending: break
                }
            }
            if active == nil, reached + 1 < line.count { states[reached + 1] = .active }
            return states
        }

        /// The word being typed, within `line`.
        var wordIndex: Int { wordStates().firstIndex(of: .active) ?? line.count - 1 }
        var target: String { line[wordIndex] }

        /// Finished words of the current line that will be kept, so the count moves word by word.
        private var liveKept: [Int] {
            let tokens = input.tokens
            return live.targets.compactMap { target in
                guard case .typed(let i) = target, tokens[i].committed, !tokens[i].excluded else { return nil }
                return i
            }
        }

        var words: Int { attempts.count + liveKept.count }
        /// Share of kept words that matched the prompt, 0...1.
        var accuracy: Double? { attempts.isEmpty ? nil : Double(matched) / Double(attempts.count) }

        /// Words per minute from the first character to the last finished word.
        var wordsPerMinute: Int? {
            let last = liveKept.last.map { input.tokens[$0].endMS } ?? attempts.last?.endMS
            guard let firstInputMS, let last, last - firstInputMS >= 1000 else { return nil }
            return Int((Double(words) / ((last - firstInputMS) / 60_000)).rounded())
        }

        /// Takes the field's whole text after an edit. When the edit finished the line,
        /// returns what the field should hold now: whatever came in after the line's last word.
        mutating func type(_ text: String, vocabulary: PromptDrill.Vocabulary, at now: Double) -> String? {
            if firstInputMS == nil, !text.allSatisfy(\.isWhitespace) { firstInputMS = now }
            input.update(text, at: now)
            if input.returned {
                guard !input.tokens.isEmpty else {
                    input = LineInput(startMS: input.startMS)
                    return ""
                }
                return finishLine(through: input.tokens.count - 1, vocabulary: vocabulary)
            }
            let finished = input.tokens.prefix { $0.committed }
            guard let last = finished.indices.last else { return nil }
            let alignment = ResearchFlow.align(typed: finished.map(\.text), target: line, partial: true)
            guard alignment.reachesEnd(with: last) else { return nil }
            return finishLine(through: last, vocabulary: vocabulary)
        }

        /// The next finished line's words to upload.
        mutating func takeBatch() -> [PromptDrill.Attempt]? {
            unbatched.isEmpty ? nil : unbatched.removeFirst()
        }

        /// Everything not yet handed out, when the session ends: a half-typed line still counts,
        /// and its unfinished last word counts only when it already matches.
        mutating func takeRest(vocabulary: PromptDrill.Vocabulary) -> [[PromptDrill.Attempt]] {
            if !input.tokens.isEmpty {
                keep(Array(input.tokens), vocabulary: vocabulary, openLast: !(input.tokens.last?.committed ?? true))
                input = LineInput(startMS: input.tokens.last?.endMS ?? input.startMS)
            }
            defer { unbatched = [] }
            return unbatched
        }

        private mutating func finishLine(through last: Int, vocabulary: PromptDrill.Vocabulary) -> String {
            let tokens = Array(input.tokens[...last])
            keep(tokens, vocabulary: vocabulary, openLast: false)
            input = LineInput(startMS: tokens[last].endMS, carrying: Array(input.tokens[(last + 1)...]))
            line = nextLine
            nextLine = Self.line(&deck, sentences: pack.sentences)
            lineNumber += 1
            return input.text
        }

        /// Records the words aligned one-to-one with targets; skipped, split, stray and
        /// excluded words are left out, and nothing after them shifts.
        private mutating func keep(_ tokens: [LineInput.Token], vocabulary: PromptDrill.Vocabulary, openLast: Bool) {
            let alignment = ResearchFlow.align(typed: tokens.map(\.text), target: line, partial: true)
            var kept: [PromptDrill.Attempt] = []
            for (j, target) in alignment.targets.enumerated() {
                guard case .typed(let i) = target, !tokens[i].excluded else { continue }
                let attempt = PromptDrill.Attempt(targetIdx: vocabulary.index(line[j]),
                                                  committedIdx: vocabulary.index(tokens[i].text),
                                                  startMS: tokens[i].startMS,
                                                  endMS: max(tokens[i].endMS, tokens[i].startMS))
                if openLast, i == tokens.count - 1, attempt.committedIdx != attempt.targetIdx { continue }
                kept.append(attempt)
            }
            attempts += kept
            matched += kept.filter { $0.targetIdx == $0.committedIdx }.count
            for start in stride(from: 0, to: kept.count, by: Self.batchWords) {
                unbatched.append(Array(kept[start..<min(start + Self.batchWords, kept.count)]))
            }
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

    /// UI tests type known sentences: `--research-ordered` deals prompts in pack order.
    static var dealsInOrder: Bool { ProcessInfo.processInfo.arguments.contains("--research-ordered") }
    #endif
}
#endif