import UIKit
import XCTest
@testable import HEX

/// The typing quality gate's replay on the iOS engine: the Android benchmark's held-out inputs
/// (`android/benchmark/typing/held-out`, #2374) typed through `FullKeyboardEngine` with the
/// language's bundled model, as `android/benchmark/typing/quality-gate.py` types them through
/// Android's. Opt-in: it skips unless `HEX_TYPING_GATE` names a folder `scripts/typing-gate.py
/// prepare` wrote (xcodebuild passes it as `TEST_RUNNER_HEX_TYPING_GATE`), with
/// `HEX_TYPING_GATE_LANGUAGE` the one language to type; `scripts/typing-gate.py run` does both and
/// scores the outputs it writes there (`output-<lang>.json`). German reads its model as with its
/// experiment on; a language with no bundled model types as the keyboard does without one.
///
/// Experiments on the same inputs (every one unset in the gate itself, which then types exactly
/// as before, each item on a fresh keyboard):
/// - `HEX_TYPING_GATE_PERSIST=1`: one learned-words list and Learn how I type journal for the
///   whole run, typed in order, and one keyboard for consecutive items that share a `session`,
///   as a phone keeps them from one message to the next. The journal's tap offsets reach the
///   decoder at the start of each item, as the keyboard's view hands them over.
/// - `HEX_TYPING_GATE_ADAPTIVE=1`: Adaptive touch learning across the run.
/// - `HEX_TYPING_GATE_HITTEST=1`: with it, Labs › Shift key targets on: the keys read touches
///   with its personal centres too (`FullKeyboardEngine.adaptiveHitTest`).
/// - `HEX_TYPING_GATE_BIAS=lx,ly,rx,ry`: key pitches added to every letter tap, by thumb zone
///   (a typist whose thumbs land off-centre).
/// - `HEX_TYPING_GATE_ENDER=/`: each space typed as that mark from the 123 page.
/// - `HEX_TYPING_GATE_SETS=noisy,clean`: only those sets.
/// - `HEX_TYPING_GATE_POOL=12`: `TypingDecoder.Parameters.candidates`.
/// - `HEX_TYPING_GATE_CONTEXT_MARGIN=7`: `TypingDecoder.Parameters.contextualValidMargin`.
/// - `HEX_TYPING_GATE_REVERTS=1`: where an item lists each word's `truth`, a word typed right
///   that space changed is taken back as people do it: delete, the strip's revert, space.
/// - `HEX_TYPING_GATE_SMART_CONTEXT=1`: Labs › Smart context autocorrect on, with the typing
///   model in the folder `HEX_TYPING_LM_DIR` names. Its answers are worked out on the test's
///   own thread, so each is there by the next key (and the decode times include them).
/// - `HEX_TYPING_GATE_LIVE=1`: Labs › Words fix themselves as you type on.
/// With any of them, `report-<lang>.json` also holds the words learned, Adaptive touch's state
/// and the decode times, with how often the letters on screen weren't the start of `want`, and
/// `shown-<lang>.json` the words as they stood before each space. An item may carry
/// `context` (the text already before the cursor), `session`, `at` (its time in seconds) and `ender` (the mark, or "\n" for return, typed in place
/// of its last space).
@MainActor
final class TypingGateReplayTests: XCTestCase {
    private struct Input: Decodable {
        struct Item: Decodable {
            let id: String
            let language: String
            let set: String?
            let taps: [[Double]]
            let want: String
            /// Typed with whatever case the keyboard's shift gives (the lowercase pass), not the
            /// case `want` has.
            let freeCase: Bool?
            let context: String?
            let session: String?
            let at: Double?
            /// The mark (or "\n" for return) typed in place of the item's last space.
            let ender: String?
            /// The word each of `want`'s words was meant to be, for `HEX_TYPING_GATE_REVERTS`.
            let truth: [String]?
        }
        let width: Double
        let geometry: [String: [String: [Double]]]
        let items: [Item]
    }

    private struct Options {
        var persists = false
        var adaptive = false
        var hitTest = false
        var bias: (left: CGVector, right: CGVector)?
        var ender: String?
        var sets: Set<String>?
        var reverts = false
        var pool: Int?
        var smartContext = false
        var live = false

        init(_ environment: [String: String]) {
            persists = environment["HEX_TYPING_GATE_PERSIST"] == "1"
            adaptive = environment["HEX_TYPING_GATE_ADAPTIVE"] == "1"
            hitTest = environment["HEX_TYPING_GATE_HITTEST"] == "1"
            if let values = environment["HEX_TYPING_GATE_BIAS"]?.split(separator: ",").compactMap({ Double($0) }), values.count == 4 {
                bias = (CGVector(dx: values[0], dy: values[1]), CGVector(dx: values[2], dy: values[3]))
            }
            ender = environment["HEX_TYPING_GATE_ENDER"].flatMap { $0.isEmpty ? nil : $0 }
            sets = environment["HEX_TYPING_GATE_SETS"].map { Set($0.split(separator: ",").map(String.init)) }
            reverts = environment["HEX_TYPING_GATE_REVERTS"] == "1"
            pool = environment["HEX_TYPING_GATE_POOL"].flatMap { Int($0) }
            smartContext = environment["HEX_TYPING_GATE_SMART_CONTEXT"] == "1"
            live = environment["HEX_TYPING_GATE_LIVE"] == "1"
        }

        var keepsAWorld: Bool { persists || adaptive }
        var reports: Bool { keepsAWorld || bias != nil || ender != nil || reverts || pool != nil || smartContext || live }
    }

    /// What a run with options keeps from item to item.
    private final class World {
        let suite = "TypingGateReplayTests-world-\(UUID().uuidString)"
        let defaults: UserDefaults
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("TypingGateReplay-\(UUID().uuidString)")
        var journal: TypingJournal?
        var adaptive: AdaptiveTouch?
        var hitTest = false
        var session: String?
        var rig: (target: FixtureTextTarget, engine: FullKeyboardEngine)?
        var now: TimeInterval = 1000
        var knownLearned: Set<String> = []
        var learned: [[String: String]] = []

        init() {
            defaults = UserDefaults(suiteName: suite)!
        }
    }

    private var spaceUs: [Int] = []
    private var letterUs: [Int] = []
    private var takenBack = 0
    private var liveUs: [Int] = []
    private var shown: [String: String] = [:]
    private var letters = (typed: 0, wrong: 0, rewritten: 0)
    /// `HEX_TYPING_GATE_SMART_CONTEXT`: the typing model every keyboard of the run reads.
    private var typingModel: KeyboardNeuralLM?

    func testReplaysTheHeldOutGate() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let folder = environment["HEX_TYPING_GATE"], let code = environment["HEX_TYPING_GATE_LANGUAGE"] else {
            throw XCTSkip("set HEX_TYPING_GATE and HEX_TYPING_GATE_LANGUAGE (scripts/typing-gate.py run)")
        }
        let input = try JSONDecoder().decode(Input.self, from: Data(contentsOf: URL(fileURLWithPath: folder + "/input.json")))
        let language = try XCTUnwrap(KeyboardLanguage(rawValue: code), code)
        let geo = try XCTUnwrap(input.geometry[code], "no geometry for \(code)")
        // A language without a bundled model (Bokmål) types as the keyboard does today: no decoder.
        let model = TypingDecoderModel.bundled(code)
        let checker = SystemTextChecker()
        checker.warmUp()
        let options = Options(environment)
        if options.smartContext {
            let installed = try XCTUnwrap(TypingLMModelStore.installed(), "HEX_TYPING_LM_DIR names no typing model")
            let suite = "TypingGateReplayTests-model-\(UUID().uuidString)"
            let own = try XCTUnwrap(UserDefaults(suiteName: suite))
            addTeardownBlock { own.removePersistentDomain(forName: suite) }
            let model = KeyboardNeuralLM(execution: .immediate, locate: { installed }, shared: nil, local: own, requiresNeuralEngine: false)
            model.warmUp()
            XCTAssertEqual(model.status, .ready)
            typingModel = model
        }
        var world: World?
        if options.keepsAWorld {
            let made = World()
            if options.persists {
                try FileManager.default.createDirectory(at: made.folder, withIntermediateDirectories: true)
                made.journal = TypingJournal(directory: made.folder, settings: TypingJournalSettings(defaults: made.defaults))
            }
            if options.adaptive {
                made.adaptive = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: made.defaults))
                made.hitTest = options.hitTest
            }
            world = made
        }
        defer {
            if let world {
                world.defaults.removePersistentDomain(forName: world.suite)
                try? FileManager.default.removeItem(at: world.folder)
            }
        }
        var outputs: [String: String] = [:]
        for item in input.items where item.language == code {
            if let sets = options.sets, !sets.contains(item.set ?? "") { continue }
            outputs[item.id] = try type(
                item, language: language, model: model, checker: checker, geo: geo, width: input.width, options: options, world: world
            )
        }
        let json = try JSONSerialization.data(withJSONObject: outputs, options: [.sortedKeys])
        try json.write(to: URL(fileURLWithPath: folder + "/output-\(code).json"))
        if options.reports {
            try report(world, language: language, to: folder + "/report-\(code).json")
            try JSONSerialization.data(withJSONObject: shown, options: [.sortedKeys])
                .write(to: URL(fileURLWithPath: folder + "/shown-\(code).json"))
        }
    }

    private func report(_ world: World?, language: KeyboardLanguage, to path: String) throws {
        func spread(_ values: [Int]) -> [String: Any] {
            let sorted = values.sorted()
            guard !sorted.isEmpty else { return ["n": 0] }
            func at(_ q: Double) -> Int { sorted[min(sorted.count - 1, Int(Double(sorted.count) * q))] }
            return ["n": sorted.count, "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": sorted.last!,
                    "mean": Double(sorted.reduce(0, +)) / Double(sorted.count)]
        }
        var out: [String: Any] = ["spaceUs": spread(spaceUs), "letterUs": spread(letterUs), "takenBack": takenBack, "liveUs": spread(liveUs),
                                  "letters": ["typed": letters.typed, "wrong": letters.wrong, "rewritten": letters.rewritten]]
        if typingModel != nil { out["smartContext"] = true }
        if let world {
            out["learned"] = world.learned
            if let adaptive = world.adaptive, let engine = world.rig?.engine {
                var offsets: [String: [Double]] = [:]
                for (letter, offset) in adaptive.offsets(for: engine.layout) {
                    offsets[String(letter)] = [Double(offset.dx), Double(offset.dy)]
                }
                out["adaptive"] = [
                    "active": adaptive.isActive,
                    "accepted": adaptive.model.contexts.map { Int($0.accepted) },
                    "sessions": adaptive.model.contexts.map { Int($0.sessions) },
                    "inUse": adaptive.model.contexts.map(\.inUse),
                    "bimodal": adaptive.model.contexts.map(\.bimodal),
                    "offsets": offsets,
                ] as [String: Any]
            }
        }
        try JSONSerialization.data(withJSONObject: out, options: [.sortedKeys]).write(to: URL(fileURLWithPath: path))
    }

    private func decoder(_ model: TypingDecoderModel?, pool: Int?) -> TypingDecoder? {
        guard let model else { return nil }
        var decoder = TypingDecoder(model: model)
        if let pool { decoder.parameters.candidates = pool }
        // Opt-in ablation of the context-only real-word margin; production defaults are
        // unchanged. The identical inputs/geometry isolate its WER and clean-change effect.
        if let raw = ProcessInfo.processInfo.environment["HEX_TYPING_GATE_CONTEXT_MARGIN"], let margin = Double(raw) {
            decoder.parameters.contextualValidMargin = margin
        }
        return decoder
    }

    /// The keyboard an item is typed on: a fresh one, or with a world the session's own, its
    /// field set to the item's context as a host does after a send.
    private func rig(
        for item: Input.Item, language: KeyboardLanguage, model: TypingDecoderModel?, checker: SystemTextChecker,
        width: Double, world: World?, pool: Int?
    ) -> (target: FixtureTextTarget, engine: FullKeyboardEngine, cleanup: () -> Void, advance: (TimeInterval) -> Void) {
        if let world {
            if let at = item.at { world.now = max(world.now + 1, at) } else { world.now += 30 }
            if let rig = world.rig, let session = item.session, session == world.session {
                while rig.target.hasText { rig.target.deleteBackward() }
                if let context = item.context, !context.isEmpty { rig.target.insertText(context) }
                rig.engine.textDidChange()
                syncTapOffsets(rig.engine, journal: world.journal, model: model)
                return (rig.target, rig.engine, {}, { world.now += $0 })
            }
            let target = FixtureTextTarget(text: item.context ?? "")
            target.autocapitalizationType = .sentences
            let store = LearnedWordsStore(defaults: world.defaults)
            store.now = { world.now }
            let autocorrect = AutocorrectEngine(checker: checker, learnedWords: store)
            autocorrect.decoder = decoder(model, pool: pool)
            autocorrect.typingLM = typingModel
            let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: autocorrect)
            engine.width = CGFloat(width)
            engine.letterOdds = model
            engine.language = language
            engine.clock = { world.now }
            engine.journal = world.journal
            engine.adaptiveTouch = world.adaptive
            engine.adaptiveHitTest = world.hitTest
            engine.configureForField()
            syncTapOffsets(engine, journal: world.journal, model: model)
            world.rig = (target, engine)
            world.session = item.session
            return (target, engine, {}, { world.now += $0 })
        }
        let target = FixtureTextTarget(text: item.context ?? "")
        target.autocapitalizationType = .sentences
        let suite = "TypingGateReplayTests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        let autocorrect = AutocorrectEngine(checker: checker, learnedWords: LearnedWordsStore(defaults: defaults))
        autocorrect.decoder = decoder(model, pool: pool)
        autocorrect.typingLM = typingModel
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target, autocorrect: autocorrect)
        engine.width = CGFloat(width)
        engine.letterOdds = model
        engine.language = language
        var now: TimeInterval = 1000
        engine.clock = { now }
        engine.configureForField()
        return (target, engine, { defaults.removePersistentDomain(forName: suite) }, { now += $0 })
    }

    /// Learn how I type's tap offsets as `FullKeyboardView` hands them to the decoder (none
    /// without a typing model).
    private func syncTapOffsets(_ engine: FullKeyboardEngine, journal: TypingJournal?, model: TypingDecoderModel?) {
        guard let journal else { return }
        engine.tapOffsets = model == nil ? [:] : TypingDecoder.offsets(from: journal.currentKeys, layout: engine.layout)
    }

    private func type(
        _ item: Input.Item, language: KeyboardLanguage, model: TypingDecoderModel?, checker: SystemTextChecker,
        geo: [String: [Double]], width: Double, options: Options, world: World?
    ) throws -> String {
        let (target, engine, cleanup, advance) = rig(
            for: item, language: language, model: model, checker: checker, width: width, world: world, pool: options.pool
        )
        defer { cleanup() }
        engine.setLiveWords(options.live)
        let prefix = target.text.count
        var wanted = ""
        let timed = options.reports

        func press(_ point: CGPoint, id: Int) {
            engine.touchBegan(id: id, at: point)
            engine.touchEnded(id: id, at: point)
            advance(0.2)
        }
        func centre(_ kind: KeyKind) throws -> CGPoint {
            let frame = try XCTUnwrap(engine.layout.key(kind), "no \(kind) key in \(item.id)").frame
            return CGPoint(x: frame.midX, y: frame.midY)
        }
        func center(_ f: [Double]) -> CGPoint { CGPoint(x: f[0] + f[2] / 2, y: f[1] + f[3] / 2) }
        // Pitches from two keys of the top row and the first of the second (AZERTY's q, w and a
        // sit on other rows than QWERTY's).
        let rows = language.letterRows
        let (k0, k1, k2) = (rows[0][0], rows[0][1], rows[1][0])
        let pitchX = (try centre(.character(k1)).x - centre(.character(k0)).x) / (center(geo[k1]!).x - center(geo[k0]!).x)
        let pitchY = (try centre(.character(k2)).y - centre(.character(k0)).y) / (center(geo[k2]!).y - center(geo[k0]!).y)
        let keyPitch = CGSize(
            width: try centre(.character(k1)).x - centre(.character(k0)).x,
            height: try centre(.character(k2)).y - centre(.character(k0)).y
        )
        let midline = engine.layout.touchAreaFrame.midX
        // French's apostrophe key types ' right after a letter (#2354, `FrenchTyping`).
        let apostrophe = engine.layout.key(.character("'")) != nil ? "'"
            : engine.layout.key(.character(FrenchTyping.key)) != nil ? FrenchTyping.key : nil
        func takes(_ key: KeyboardKey) -> Bool {
            key.kind == .space || key.character.map { $0 == "'" || $0 == FrenchTyping.key || ($0.count == 1 && $0.first!.isLetter) } == true
        }
        let planned = Array(item.want)
        XCTAssertEqual(planned.count, item.taps.count, item.id)
        let truths = options.reverts ? item.truth : nil
        var wordIndex = 0
        func plain(_ text: String) -> String { text.lowercased().replacingOccurrences(of: "'", with: "") }
        func wordBeforeCursor(droppingSpace: Bool) -> String? {
            let before = SmartPunctuation.plain(target.documentContextBeforeInput ?? "")
            return AutocorrectEngine.currentToken(in: droppingSpace && before.last == " " ? String(before.dropLast()) : before)
        }
        /// A word typed right that space changed: delete takes only the space, the strip's
        /// left slot puts back what was typed, and space keeps it.
        func takeBack(_ typed: String?, truth: String) throws {
            guard let typed, plain(typed) == plain(truth), let now = wordBeforeCursor(droppingSpace: true), plain(now) != plain(typed) else { return }
            engine.deleteBackward()
            if let revert = engine.suggestions.first(where: { $0.kind == .revert }) {
                engine.acceptSuggestion(revert)
                takenBack += 1
            }
            press(try centre(.space), id: 60_000 + wordIndex)
        }
        for (i, tap) in item.taps.enumerated() {
            let ch = planned[i]
            let lower = String(ch).lowercased()
            if item.freeCase != true, ch.isLetter, engine.layout.layer == .letters, engine.isUppercase != ch.isUppercase {
                press(try centre(.shift), id: 30_000 + i)
            }
            if tap == [-1, -1] {
                // A letter without a key of its own, picked from its key's long-press menu.
                let base = String(lower.decomposedStringWithCanonicalMapping.unicodeScalars.first.map(Character.init) ?? Character(lower))
                let point = try centre(.character(lower == "ß" ? "s" : lower == "ł" ? "l" : base))
                engine.touchBegan(id: i, at: point)
                engine.openAccentMenuIfEligible(forTouch: i)
                let menu = try XCTUnwrap(engine.activeAccentMenu, "no accent menu for \(ch) in \(item.id)")
                let index = try XCTUnwrap(menu.options.firstIndex { $0.lowercased() == lower }, "\(ch) not in \(menu.options)")
                let cell = menu.cellFrames[index]
                engine.touchEnded(id: i, at: CGPoint(x: cell.midX, y: cell.midY))
                advance(0.2)
                continue
            }
            if ch == "'", apostrophe == nil {
                // No apostrophe key among the letters: the 123 page's, then back to the letters.
                press(try centre(.layerSwitch(.numbers)), id: 10_000 + i)
                press(try centre(.character("'")), id: i)
                if engine.layout.layer != .letters, i + 1 < planned.count, planned[i + 1] != " " {
                    press(try centre(.layerSwitch(.letters)), id: 20_000 + i)
                }
                continue
            }
            let space = ch == " "
            if space, let ender = options.ender ?? (i == planned.count - 1 ? item.ender : nil) {
                if ender == "\n" {
                    press(try centre(.returnKey), id: i)
                } else {
                    // The mark in the space's place, from the 123 page, then back to the letters.
                    press(try centre(.layerSwitch(.numbers)), id: 40_000 + i)
                    press(try centre(.character(ender)), id: i)
                }
                if timed, engine.spaceDecodeUs > 0 { spaceUs.append(engine.spaceDecodeUs) }
                if engine.layout.layer != .letters {
                    press(try centre(.layerSwitch(.letters)), id: 50_000 + i)
                }
                continue
            }
            let name = space ? "space" : lower
            let kind: KeyKind = space ? .space : .character(ch == "'" ? apostrophe! : lower)
            let dst = try XCTUnwrap(engine.layout.key(kind), "no \(name) key in \(item.id)").frame
            var p = CGPoint(x: dst.midX, y: dst.midY)
            if let f = geo[name] {
                let src = center(f)
                p = CGPoint(x: dst.midX + (tap[0] - src.x) * (space ? dst.width / f[2] : pitchX),
                            y: dst.midY + (tap[1] - src.y) * pitchY)
            }
            if !space, ch.isLetter, let bias = options.bias {
                let shift = dst.midX > midline + 1 ? bias.right : bias.left
                p = CGPoint(x: p.x + shift.dx * keyPitch.width, y: p.y + shift.dy * keyPitch.height)
            }
            if engine.layout.hitTest(p).map(takes) != true {
                // The synthetic rows are taller than Hex's: a touch outside Hex's keys, or on 123,
                // shift, delete or the globe, goes to the nearest letter or space bar's edge.
                let nearest = engine.layout.keys.filter(takes).min { a, b in
                    func d(_ f: CGRect) -> CGFloat { hypot(max(f.minX - p.x, 0, p.x - f.maxX), max(f.minY - p.y, 0, p.y - f.maxY)) }
                    return d(a.hitFrame) < d(b.hitFrame)
                }!.hitFrame
                p = CGPoint(x: min(max(p.x, nearest.minX + 0.5), nearest.maxX - 0.5),
                            y: min(max(p.y, nearest.minY + 0.5), nearest.maxY - 0.5))
            }
            let typed = space && truths != nil ? wordBeforeCursor(droppingSpace: false) : nil
            let before = timed ? wordBeforeCursor(droppingSpace: false) ?? "" : ""
            press(p, id: i)
            if timed, !space, ch.isLetter {
                wanted += lower
                let now = plain(wordBeforeCursor(droppingSpace: false) ?? "")
                letters.typed += 1
                if now != wanted { letters.wrong += 1 }
                if now.dropLast() != plain(before) { letters.rewritten += 1 }
                if options.live { liveUs.append(engine.liveWords.decodeUs) }
            } else if timed, space {
                shown[item.id, default: ""] += before + " "
                wanted = ""
            }
            if timed {
                if space {
                    if engine.spaceDecodeUs > 0 { spaceUs.append(engine.spaceDecodeUs) }
                } else {
                    letterUs.append(engine.stripDecodeUs)
                }
            }
            if space {
                if let truths, wordIndex < truths.count { try takeBack(typed, truth: truths[wordIndex]) }
                wordIndex += 1
            }
        }
        if let world {
            for word in engine.autocorrect.learnedWords.words where world.knownLearned.insert(word).inserted {
                world.learned.append(["word": word, "item": item.id])
            }
        }
        return String(target.text.dropFirst(prefix))
    }
}