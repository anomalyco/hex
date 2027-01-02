#if HEX_RESEARCH
import Foundation

nonisolated enum PromptDrill {
    enum Split: String, CaseIterable, Codable, Sendable { case train, holdout }
    struct Pack: Identifiable, Sendable {
        let id: String
        let title: String
        let hint: String
        /// Prompts are whole sentences, typed one after another; otherwise single words.
        let sentences: Bool
        let train: [String]
        let holdout: [String]
        /// What the stream shows: sentences, or single words.
        func prompts(_ split: Split) -> [String] { split == .train ? train : holdout }
        /// Every target word, in prompt order. Sentences are plain words separated by single spaces.
        func words(_ split: Split) -> [String] {
            sentences ? prompts(split).flatMap { $0.split(separator: " ").map(String.init) } : prompts(split)
        }
    }
    // Independently authored, non-sensitive prompts. Holdout words never enter a training pack,
    // in this pack or any other. Sentences avoid punctuation so Space alone moves on.
    static let packs: [Pack] = [
        .init(id: "sentences", title: "Sentences", hint: "Type each sentence naturally. Space after the last word moves on.", sentences: true,
              train: [
                "the quick brown fox can jump over the fence",
                "we should grab coffee before the meeting tomorrow morning",
                "the weather looks really nice for a walk today",
                "they thought the movie was different from the book",
                "are you coming to the party on saturday night",
                "my phone battery died right in the middle of lunch",
                "please send me the address when you get a chance",
                "we drove through the hills because the highway was closed",
                "their dog is sitting over there by the door",
                "this would be a great place for a picnic",
                "let me know what time works best for you",
                "the kids played outside until the street lights came on",
                "our train leaves at seven so pack tonight",
                "can you pick up some milk on the way home",
                "the coffee shop around the corner makes amazing muffins",
                "it was really cold this morning so wear a jacket",
                "we need to separate the recycling from the trash",
                "thanks for helping me move all those heavy boxes",
                "the meeting got moved to thursday afternoon at three",
                "your package should arrive sometime between noon and five",
                "we watched a different movie because the tickets sold out",
                "the library is quiet enough to read for hours",
                "let us cook pasta and salad for dinner tonight",
                "the bus was late again so we walked to work",
                "remember to water the plants while we are away",
                "the new keyboard feels fast and really easy to use",
                "we spent the whole weekend fixing up the garden",
                "the bakery sells fresh bread every morning at six",
                "call me when you get back from the store",
                "this recipe needs two eggs and a cup of sugar",
                "the sun finally came out after a long rainy week",
                "we are thinking about a road trip next summer",
                "the cat jumped onto the couch and fell asleep",
                "good luck on your exam tomorrow you will do great",
                "the river looks calm and clear in the evening",
                "we always forget where we parked the car"
              ],
              holdout: [
                "she left her scarf near his desk yesterday",
                "he could hardly hear them above noisy crowds",
                "these biscuits taste even better with hot cocoa",
                "if snow falls then which roads might close",
                "most neighbors wave as each jogger passes",
                "an owl hooted somewhere deep inside dark woods",
                "could she borrow his ladder during spring cleaning",
                "many guests arrived early with wrapped gifts",
                "which hat suits her purple shoes",
                "both twins had never seen snow falling",
                "he baked cherry pie then shared slices",
                "nobody noticed his soft whistle as dusk settled"
              ]),
        .init(id: "core", title: "QWERTY", hint: "Type each word naturally. Space moves on.", sentences: false,
              train: [
                "quick", "brown", "jump", "velvet", "water", "table", "window", "simple", "planet", "yellow",
                "orange", "pocket", "ticket", "candle", "basket", "monkey", "rocket", "silver", "forest", "little",
                "number", "letter", "button", "happy", "travel", "kitchen", "pencil", "market", "family", "animal",
                "minute", "wonder", "picture", "doctor", "music", "island", "mountain", "school", "paper", "bottle",
                "cookie", "lemon", "guitar", "camera", "pillow", "dragon", "zebra"
              ],
              holdout: [
                "bright", "cloud", "frost", "jungle", "moss", "marble", "harbor", "lantern", "meadow", "copper",
                "falcon", "tunnel", "cactus", "walnut", "pepper", "saddle", "glacier", "thunder", "orchard",
                "ribbon", "sparrow", "willow"
              ]),
        .init(id: "accuracy", title: "Fast thumbs", hint: "Keep your usual speed. Don’t fix a miss.", sentences: false,
              train: [
                "minimum", "parallel", "rhythm", "necessary", "separate", "jump", "definitely", "recommend",
                "occasion", "embarrass", "possess", "address", "beginning", "believe", "calendar", "conscious",
                "exceed", "foreign", "guarantee", "immediately", "independent", "maintenance", "noticeable",
                "possession", "privilege", "receive", "referred", "success", "until", "weird", "apparent", "balloon",
                "different", "really", "succeed", "tattoo", "villain"
              ],
              holdout: [
                "millennium", "accommodate", "committee", "occurred", "liaison", "acquaintance", "bureaucracy",
                "conscience", "fluorescent", "hierarchy", "mischievous", "threshold", "vacuum", "withhold",
                "zucchini", "broccoli", "cappuccino"
              ]),
        .init(id: "swipe", title: "Swipe", hint: "Swipe each word in one stroke. The space comes with the next swipe.", sentences: false,
              train: [
                "people", "question", "zigzag", "always", "tomorrow", "beautiful", "together", "important",
                "remember", "something", "everything", "understand", "wonderful", "adventure", "chocolate",
                "butterfly", "computer", "keyboard", "favorite", "interesting", "neighborhood", "possible",
                "probably", "birthday", "breakfast", "sandwich", "umbrella", "vacation", "saturday", "thursday",
                "wednesday", "elephant", "strawberry", "pineapple", "hospital", "weekend", "restaurant", "sweater"
              ],
              holdout: [
                "knowledge", "yesterday", "awkward", "puzzle", "withdraw", "blueprint", "crocodile", "dumpling",
                "flamingo", "gymnasium", "kangaroo", "lighthouse", "quizzical", "squirrel", "typewriter",
                "xylophone", "jukebox"
              ]),
        .init(id: "bilingual", title: "Bilingual", hint: "English mixed with Spanish, German, French and Norwegian.", sentences: false,
              train: [
                "hello", "gracias", "garden", "danke", "morning", "bonjour", "evening", "takk", "hola", "amigo",
                "casa", "noche", "playa", "perro", "guten", "bitte", "freund", "schön", "über", "merci", "salut",
                "maison", "soleil", "bonsoir", "hei", "venn", "fjell", "hyggelig", "friend", "sunset", "coffee",
                "breakfast"
              ],
              holdout: [
                "welcome", "mañana", "flower", "straße", "sunrise", "bientôt", "winter", "blå", "adiós", "cerveza",
                "tschüss", "brötchen", "château", "fenêtre", "smørbrød", "kjære"
              ]),
        .init(id: "oov", title: "Code", hint: "Keep the exact spelling and capitals. Watch autocorrect.", sentences: false,
              train: [
                "camelCase", "serde", "bunx", "useMemo", "xcodegen", "useState", "async", "await", "tsconfig",
                "println", "stdout", "npm", "cargo", "rebase", "kubectl", "dotenv", "webpack", "eslint", "pytest",
                "numpy", "dataclass", "impl", "struct", "enum", "mutex", "localhost", "onClick", "getElementById",
                "max_retries", "README"
              ],
              holdout: [
                "snake_case", "tokio", "useEffect", "rustfmt", "swiftlint", "useReducer", "pnpm", "clippy",
                "serde_json", "setTimeout", "pyproject", "sqlx", "vite", "errno"
              ]),
    ]

    /// Every target word in every pack and split: exactly the words in `vocabulary.json`.
    static var allWords: Set<String> {
        Set(packs.flatMap { pack in Split.allCases.flatMap { pack.words($0) } })
    }

    /// Index 0 is unknown, never a guessed word. Hash exactly JSON.stringify(words) + newline.
    struct Vocabulary: Sendable {
        let words: [String]
        let sha256: String
        private let positions: [String: Int]
        init(words: [String]) throws {
            self.words = [""] + Set(words.filter { !$0.isEmpty }).sorted { $0.utf16.lexicographicallyPrecedes($1.utf16) }
            positions = Dictionary(self.words.enumerated().map { ($1, $0) }) { first, _ in first }
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.withoutEscapingSlashes]
            var bytes = try encoder.encode(self.words)
            bytes.append(10)
            sha256 = ResearchGeometry.sha256(bytes)
        }
        func index(_ word: String) -> Int {
            positions[word.trimmingCharacters(in: .whitespacesAndNewlines)] ?? 0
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
        guard words == vocabulary.words, ResearchGeometry.sha256(bytes) == vocabulary.sha256,
              // Every prompt word has an index (no target is ever "unknown"), and no holdout
              // word is also a training word anywhere.
              allWords.isSubset(of: words),
              Set(packs.flatMap(\.train).flatMap { $0.split(separator: " ").map(String.init) })
                .isDisjoint(with: packs.flatMap(\.holdout).flatMap { $0.split(separator: " ").map(String.init) }) else {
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
        let boundaries = ResearchSieve.Boundaries(raw)
        for attempt in attempts {
            guard vocabulary.words.indices.contains(attempt.targetIdx), attempt.targetIdx > 0,
                  vocabulary.words.indices.contains(attempt.committedIdx) else { throw ResearchSieve.Failure.invalid }
            var options = ResearchSieve.Options(device: device, startMS: attempt.startMS, endMS: attempt.endMS, latestSession: true)
            // A word runs from the Space that ended the word before to the Space that ends it,
            // so the next word's first key, down before this word's Space lifts, is never lost.
            let start = boundaries.snap(attempt.startMS)
            options.gestureStartMS = start
            options.gestureEndMS = max(boundaries.snap(attempt.endMS, after: start), start)
            let payload = try ResearchSieve.convert(raw, options: options)
            let selected = try ResearchSieve.selected(raw, options: options)
            guard let first = selected.first(where: { $0.type == "touch" && $0.phase == .began }) else {
                throw ResearchSieve.Failure.noTouches
            }
            let clock = try ResearchSieve.clock(first)
            if origin == nil { origin = clock }
            let relativeBase = try ResearchSieve.count(clock - origin!)
            // Words start in order. Two thumbs overlap, so a word's first key may come down
            // before the last word's Space lifts: that's real typing, not a reason to drop it.
            if let previous = events.last?.touches.first, relativeBase < previous.tRelMs {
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
        self.init([payload], vocabulary: vocabulary, tapDecodeUs: tapDecodeUs)
    }

    /// One summary across several uploads of the same session; each has its own clock.
    init(_ payloads: [KeyboardTouchPayload], vocabulary: PromptDrill.Vocabulary? = nil, tapDecodeUs: [Int] = []) {
        var offsets: [Double] = []
        var decode = tapDecodeUs
        for payload in payloads {
            let times = payload.events.flatMap(\.touches).map(\.tRelMs)
            durationMS += (times.max() ?? 0) - (times.min() ?? 0)
        }
        for (payload, event) in payloads.flatMap({ payload in payload.events.map { (payload, $0) } }) {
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
