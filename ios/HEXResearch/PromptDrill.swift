#if HEX_RESEARCH
import Foundation

nonisolated enum PromptDrill {
    enum Split: String, CaseIterable, Codable, Sendable { case train, holdout }
    struct Pack: Identifiable, Sendable {
        let id: String
        let title: String
        let hint: String
        let train: [String]
        let holdout: [String]
        func words(_ split: Split) -> [String] { split == .train ? train : holdout }
    }
    // Independently authored, non-sensitive words. Holdout tokens never enter a training pack.
    static let packs: [Pack] = [
        .init(id: "core", title: "QWERTY", hint: "Type each word naturally, then tap space.",
              train: ["quick", "brown", "jump", "velvet", "water"],
              holdout: ["bright", "cloud", "frost", "jungle", "moss"]),
        .init(id: "accuracy", title: "Fast thumbs", hint: "Keep your usual speed. Don’t fix a miss.",
              train: ["minimum", "parallel", "rhythm", "necessary", "separate"],
              holdout: ["millennium", "accommodate", "committee", "occurred", "liaison"]),
        .init(id: "swipe", title: "Swipe", hint: "Swipe each word in one stroke, then tap space.",
              train: ["people", "question", "zigzag", "always", "tomorrow"],
              holdout: ["knowledge", "yesterday", "awkward", "puzzle", "withdraw"]),
        .init(id: "bilingual", title: "Bilingual", hint: "English mixed with Spanish, German, French and Norwegian.",
              train: ["hello", "gracias", "garden", "danke", "morning", "bonjour", "evening", "takk"],
              holdout: ["welcome", "mañana", "flower", "straße", "sunrise", "bientôt", "winter", "blå"]),
        .init(id: "oov", title: "Code", hint: "Keep the exact spelling and capitals. Watch autocorrect.",
              train: ["camelCase", "serde", "bunx", "useMemo", "xcodegen"],
              holdout: ["snake_case", "tokio", "useEffect", "rustfmt", "swiftlint"]),
    ]

    /// Index 0 is unknown, never a guessed word. Hash exactly JSON.stringify(words) + newline.
    struct Vocabulary: Sendable {
        let words: [String]
        let sha256: String
        init(words: [String]) throws {
            self.words = [""] + Set(words.filter { !$0.isEmpty }).sorted { $0.utf16.lexicographicallyPrecedes($1.utf16) }
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.withoutEscapingSlashes]
            var bytes = try encoder.encode(self.words)
            bytes.append(10)
            sha256 = ResearchGeometry.sha256(bytes)
        }
        func index(_ word: String) -> Int {
            words.firstIndex(of: word.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 0
        }
    }

    struct Attempt: Sendable {
        var targetIdx: Int
        var committedIdx: Int
        var startMS: Double
        var endMS: Double
    }

    static func vocabulary() throws -> Vocabulary {
        guard let url = Bundle.main.url(forResource: "vocabulary", withExtension: "json") else {
            throw ResearchSieve.Failure.invalid
        }
        let bytes = try Data(contentsOf: url)
        let words = try JSONDecoder().decode([String].self, from: bytes)
        let vocabulary = try Vocabulary(words: words)
        guard words == vocabulary.words, ResearchGeometry.sha256(bytes) == vocabulary.sha256 else {
            throw ResearchSieve.Failure.invalid
        }
        return vocabulary
    }

    static func encode(_ data: Data, attempts: [Attempt], vocabulary: Vocabulary,
                       device: KeyboardTouchPayload.Device = .init()) throws -> KeyboardTouchPayload {
        try encode(ResearchSieve.rows(data), attempts: attempts, vocabulary: vocabulary, device: device)
    }

    static func encode(_ raw: [ResearchSieve.Row], attempts: [Attempt], vocabulary: Vocabulary,
                       device: KeyboardTouchPayload.Device = .init()) throws -> KeyboardTouchPayload {
        guard !attempts.isEmpty, attempts.count <= 200 else { throw ResearchSieve.Failure.noTouches }
        var events: [KeyboardTouchPayload.Event] = []
        var layouts: [String: KeyboardTouchPayload.Layout] = [:]
        var language: KeyboardTouchPayload.Language?
        var origin: Double?
        var previousLanguage: KeyboardTouchPayload.LanguageCode?
        for attempt in attempts {
            guard vocabulary.words.indices.contains(attempt.targetIdx), attempt.targetIdx > 0,
                  vocabulary.words.indices.contains(attempt.committedIdx) else { throw ResearchSieve.Failure.invalid }
            let options = ResearchSieve.Options(device: device, startMS: attempt.startMS, endMS: attempt.endMS, latestSession: true)
            let payload = try ResearchSieve.convert(raw, options: options)
            let selected = try ResearchSieve.selected(raw, options: options)
            guard let first = selected.first(where: { $0.type == "touch" && $0.phase == .began }) else {
                throw ResearchSieve.Failure.noTouches
            }
            let clock = try ResearchSieve.clock(first)
            if origin == nil { origin = clock }
            let relativeBase = try ResearchSieve.count(clock - origin!)
            if let previous = events.last?.touches.last, relativeBase < previous.tRelMs {
                throw ResearchSieve.Failure.invalid
            }
            let swipeRows = selected.filter { $0.type == "ui" && $0.action == "swipe_end" && !($0.readings ?? []).isEmpty }
            // An attempt is one word. Never claim a retry trajectory was the successful one.
            guard swipeRows.count <= 1 else { throw ResearchSieve.Failure.invalid }
            let readings = Array((swipeRows.first?.readings ?? []).prefix(4)).map { vocabulary.index($0) }
            let swipe = payload.events.first { $0.interaction == .swipe }
            var event = KeyboardTouchPayload.Event(
                interaction: swipe == nil ? .tap : .swipe,
                touches: payload.events.flatMap(\.touches).sorted { $0.tRelMs < $1.tRelMs },
                swipe: swipe?.swipe,
                autocorrect: payload.events.compactMap(\.autocorrect).last,
                vocabRef: .init(vocabSha256: vocabulary.sha256, targetIdx: attempt.targetIdx,
                                committedIdx: attempt.committedIdx, top4Idx: readings)
            )
            if event.swipe != nil {
                event.swipe?.chosenRank = readings.firstIndex(of: attempt.targetIdx).map { .hit($0 + 1) } ?? .miss
            }
            for i in event.touches.indices { event.touches[i].tRelMs += relativeBase }
            for layout in payload.layouts { layouts[layout.layoutHash] = layout }
            if language == nil { language = payload.language; language?.switches = [] }
            if let previousLanguage, previousLanguage != payload.language.primary {
                language?.switches.append(.init(atRelMs: relativeBase, via: .autoDetect, to: payload.language.primary))
            }
            if let partner = payload.language.partner { language?.partner = partner }
            language?.switches += payload.language.switches.map {
                .init(atRelMs: $0.atRelMs + relativeBase, via: $0.via, to: $0.to)
            }
            previousLanguage = payload.language.switches.last?.to ?? payload.language.primary
            events.append(event)
        }
        let payload = KeyboardTouchPayload(mode: .promptDrill, device: device, language: language!,
                                           layouts: layouts.values.sorted { $0.layoutHash < $1.layoutHash }, events: events)
        _ = try payload.json()
        return payload
    }
}

nonisolated struct ResearchSummary {
    /// Prompted words with a known target; 0 for a free-typing session.
    var words = 0
    /// Finger-downs across every event.
    var touches = 0
    /// First touch to last, in milliseconds.
    var durationMS = 0
    var offsetPoints: Double?
    var swipeTop1: Int = 0
    var swipeTop4: Int = 0
    var swipeCount: Int = 0
    var undos: Int = 0
    var p50Us: Int?
    var p95Us: Int?

    init(_ payload: KeyboardTouchPayload, vocabulary: PromptDrill.Vocabulary? = nil, tapDecodeUs: [Int] = []) {
        var offsets: [Double] = []
        var decode = tapDecodeUs
        let times = payload.events.flatMap(\.touches).map(\.tRelMs)
        durationMS = (times.max() ?? 0) - (times.min() ?? 0)
        for event in payload.events {
            if event.vocabRef != nil { words += 1 }
            touches += event.touches.filter { $0.phase == .began }.count
            if let swipe = event.swipe {
                decode.append(swipe.decodeUs)
                // Only known prompt targets support accuracy denominators.
                if event.vocabRef != nil {
                    swipeCount += 1
                    if swipe.chosenRank == .hit(1) { swipeTop1 += 1 }
                    if case .hit = swipe.chosenRank { swipeTop4 += 1 }
                }
            }
            if let correction = event.autocorrect {
                if correction.undone { undos += 1 }
                if let us = correction.decodeUs { decode.append(us) }
            }
            guard event.interaction == .tap, let ref = event.vocabRef, let vocabulary else { continue }
            let letters = Array(vocabulary.words[ref.targetIdx].lowercased()).map(String.init)
            let taps = event.touches.filter { $0.phase == .began && $0.resolvedKeyId < 240 }
            // Do not misalign an edited or partial word with the target.
            guard taps.count == letters.count else { continue }
            for (touch, letter) in zip(taps, letters) {
                guard let key = payload.layouts.first(where: { $0.layoutHash == touch.layoutHash })?
                    .keys.first(where: { $0.id == ResearchGeometry.keyID(letter) }) else { continue }
                offsets.append(hypot(Double(touch.x - key.x) - Double(key.width) / 2,
                                     Double(touch.y - key.y) - Double(key.height) / 2))
            }
        }
        if !offsets.isEmpty { offsetPoints = offsets.reduce(0, +) / Double(offsets.count) }
        decode.sort()
        if !decode.isEmpty {
            p50Us = decode[Int(ceil(Double(decode.count) * 0.50)) - 1]
            p95Us = decode[Int(ceil(Double(decode.count) * 0.95)) - 1]
        }
    }
}
#endif
