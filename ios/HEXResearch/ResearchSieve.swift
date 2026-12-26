#if HEX_RESEARCH
import Foundation

nonisolated enum ResearchSieve {
    enum Failure: Error, LocalizedError {
        case invalid, noTouches, multipleSessions, incomplete, tooLarge, missingLayout, noLog, unreadable
        var errorDescription: String? {
            switch self {
            case .noLog: "No log from Hex Research Keyboard yet. Switch to it with the globe key, type, then try again."
            case .unreadable: "Couldn’t read Hex Research Keyboard’s log. Try again in a moment."
            case .invalid: "The log contains unsupported data. Choose another session."
            case .noTouches: "No touches from Hex Research Keyboard. Switch to it with the globe key, type the words, then try again."
            case .multipleSessions: "Choose a single keyboard session."
            case .incomplete: "The keyboard is still saving your last touch. Wait a moment, then read again."
            case .tooLarge: "This session exceeds the drop limit. Choose a shorter interval."
            case .missingLayout: "The keyboard geometry is missing. Reopen the Hex keyboard and record again."
            }
        }
    }

    struct Options: Sendable {
        var device = KeyboardTouchPayload.Device()
        var primary: KeyboardTouchPayload.LanguageCode = .en
        var partner: KeyboardTouchPayload.LanguageCode?
        var session: String?
        /// Local wall-clock bounds are selection inputs only, never output fields.
        var startMS: Double?
        var endMS: Double?
        var latestSession = false
        /// Prompt drills: touches go by the moment their finger came down, whole gestures
        /// included, within (gestureStartMS, gestureEndMS]. A touch that starts in one word's
        /// window and lifts in the next (two thumbs overlapping) belongs to exactly one word.
        var gestureStartMS: Double?
        var gestureEndMS: Double?
    }

    /// How far back a word boundary can move onto the Space (or Return) touch that ended the
    /// word: the app sees the space a moment after the finger came down, and with two thumbs
    /// the next word's first key can come down in between.
    static let snapReachMS: Double = 400

    /// Where words end in the log: Space and Return finger-downs, and swipe ends, by wall clock.
    struct Boundaries: Sendable {
        var terminators: [Double] = []
        var swipeEnds: [Double] = []

        init(_ rows: [Row]) {
            for row in rows {
                guard let t = row.t else { continue }
                if row.type == "touch", row.phase == .began, row.key == "space" || row.key == "return" {
                    terminators.append(t)
                } else if row.type == "ui", row.action == "swipe_end" {
                    swipeEnds.append(t)
                }
            }
            terminators.sort()
            swipeEnds.sort()
        }

        /// The Space or Return finger-down at most `snapReachMS` before `ms` and after `floor`,
        /// or `ms` itself. Never across a swipe: a swiped word ends where the app saw it.
        func snap(_ ms: Double, after floor: Double = -.infinity) -> Double {
            guard let t = Self.last(in: terminators, atOrBefore: ms), t > floor, ms - t <= ResearchSieve.snapReachMS
            else { return ms }
            if let swipe = Self.last(in: swipeEnds, atOrBefore: ms), swipe > t { return ms }
            return t
        }

        private static func last(in sorted: [Double], atOrBefore ms: Double) -> Double? {
            var low = 0, high = sorted.count
            while low < high {
                let mid = (low + high) / 2
                if sorted[mid] <= ms { low = mid + 1 } else { high = mid }
            }
            return low > 0 ? sorted[low - 1] : nil
        }
    }

    /// This input type intentionally has no context, document, dictation, or arbitrary fields.
    struct Row: Decodable {
        struct Key: Decodable { var id: String; var frame: [Double] }
        var type: String
        var session: String?
        var t: Double?
        var mt: Double?
        var ts: Double?
        var hash: String?
        var layout: String?
        var keys: [Key]?
        var language: String?
        var partnerLanguage: String?
        var phase: KeyboardTouchPayload.Touch.Phase?
        var id: Int?
        var x: Double?
        var y: Double?
        var r: Double?
        var key: String?
        var under: UnderKey
        var action: String?
        var op: String?
        var src: String?
        var points: Int?
        var ms: Double?
        var decode_us: Int?
        var chosenRank: KeyboardTouchPayload.Event.Rank?
        var topScore: Double?
        var margin: Double?
        var editDist: Int?
        var keyDist: Int?
        var fromInDict: Bool?
        var toInDict: Bool?
        var revertedVia: KeyboardTouchPayload.Event.Autocorrect.Revert?
        // Used only by prompt-drill's allowlisted vocabulary lookup, never encoded directly.
        var readings: [String]?
    }

    /// The bridge distinguishes an absent hit-test result from explicit outside-key null.
    struct UnderKey: Decodable {
        var id: Int?
        init() { id = nil }
        init(from decoder: Decoder) throws {
            let value = try decoder.singleValueContainer()
            id = value.decodeNil() ? 255 : ResearchGeometry.keyID(try value.decode(String.self))
        }
    }

    /// Decodes the log's lines. `live` reads a log the keyboard may be writing right now: a
    /// last line without its newline is still being written and waits for the next read, and
    /// a damaged line that isn't a touch or a layout is passed over instead of failing it all.
    static func rows(_ data: Data, live: Bool = false) throws -> [Row] {
        guard data.count <= 64 * 1024 * 1024 else { throw Failure.tooLarge }
        var body = data[...]
        if live {
            guard let end = body.lastIndex(of: 10) else { return [] }
            body = body[...end]
        }
        struct Kind: Decodable { var type: String? }
        let decoder = JSONDecoder()
        var rows: [Row] = []
        for line in body.split(separator: 10) where !line.allSatisfy({ $0 == 32 || $0 == 13 }) {
            do {
                rows.append(try decoder.decode(Row.self, from: Data(line)))
            } catch {
                // Parser diagnostics can contain input text: never pass them on.
                guard live else { throw Failure.invalid }
                // Not even JSON: an interrupted write. Pass it over.
                guard let kind = try? decoder.decode(Kind.self, from: Data(line)) else { continue }
                // A touch or layout this app can't read means the format changed: say so.
                if kind.type == "touch" || kind.type == "layout" { throw Failure.invalid }
            }
        }
        return rows
    }

    static func selected(_ rows: [Row], options: Options) throws -> [Row] {
        func inWindow(_ row: Row) -> Bool {
            if let start = options.startMS, (row.t ?? -.infinity) < start { return false }
            if let end = options.endMS, (row.t ?? .infinity) > end { return false }
            return true
        }
        let window: [Row]
        if let gestureStart = options.gestureStartMS, let gestureEnd = options.gestureEndMS {
            struct Finger: Hashable { let session: String?; let id: Int }
            // No real gesture lasts this long; it bounds the scan.
            let reach = 15_000.0
            var open: [Finger: Bool] = [:]
            var picked: [Row] = []
            for row in rows {
                guard row.type == "touch" else {
                    if inWindow(row) { picked.append(row) }
                    continue
                }
                guard let t = row.t, t > gestureStart - reach, t <= gestureEnd + reach, let id = row.id else { continue }
                let finger = Finger(session: row.session, id: id)
                if row.phase == .began { open[finger] = t > gestureStart && t <= gestureEnd }
                if open[finger] == true { picked.append(row) }
                if row.phase == .ended || row.phase == .cancelled { open[finger] = nil }
            }
            window = picked
        } else {
            window = rows.filter(inWindow)
        }
        let touches = window.filter { $0.type == "touch" }
        guard !touches.isEmpty else { throw Failure.noTouches }
        let sessions = Set(touches.map(\.session))
        if options.session == nil, !options.latestSession, sessions.count > 1 { throw Failure.multipleSessions }
        let session = options.session ?? (options.latestSession ? touches.last?.session : touches.first?.session)
        guard let session else { throw Failure.invalid }
        return window.filter { $0.session == session }
    }

    static func convert(_ data: Data, options: Options = Options()) throws -> KeyboardTouchPayload {
        try convert(rows(data), options: options)
    }

    static func convert(_ all: [Row], options: Options = Options()) throws -> KeyboardTouchPayload {
        let windowed = options.startMS != nil || options.endMS != nil || options.gestureEndMS != nil
        let selected = try selected(all, options: options)
        guard let first = selected.first(where: { $0.type == "touch" && $0.phase == .began }) else { throw Failure.noTouches }
        let origin = try clock(first)
        let referenced = Set(selected.filter { $0.type == "touch" }.compactMap(\.layout))
        var definitions: [String: KeyboardTouchPayload.Layout] = [:]
        for row in all where row.type == "layout" && referenced.contains(row.hash ?? "") {
            guard let source = row.hash, let raw = row.keys else { continue }
            let keys = try raw.map { key -> KeyboardTouchPayload.Layout.Key in
                guard key.frame.count == 4 else { throw Failure.invalid }
                return try .init(id: ResearchGeometry.keyID(key.id), x: coordinate(key.frame[0]),
                                 y: coordinate(key.frame[1]), width: coordinate(key.frame[2]), height: coordinate(key.frame[3]))
            }.sorted { $0.id < $1.id }
            guard (1...256).contains(keys.count), Set(keys.map(\.id)).count == keys.count,
                  keys.allSatisfy({ $0.id != 255 && $0.width > 0 && $0.height > 0 }) else { throw Failure.invalid }
            let layout = KeyboardTouchPayload.Layout(layoutHash: ResearchGeometry.hash(keys), keys: keys)
            if let previous = definitions[source], previous != layout { throw Failure.invalid }
            definitions[source] = layout
        }
        var used: [String: KeyboardTouchPayload.Layout] = [:]
        var events: [KeyboardTouchPayload.Event] = []
        var active: [Int: Int] = [:]
        var latest: Int?
        var correction: Int?
        var language = KeyboardTouchPayload.Language(primary: options.primary, partner: options.partner)
        // Infer active pair from the latest language/layout record preceding the first touch.
        for row in all where row.session == first.session && (row.mt ?? .infinity) <= origin {
            if (row.type == "layout" || row.action == "keyboard_language"), let code = row.language {
                language.primary = .init(log: code)
            }
            if let partner = row.partnerLanguage { language.partner = .init(log: partner) }
        }
        var currentLanguage = language.primary
        var via = KeyboardTouchPayload.Language.Switch.Via.autoDetect
        for row in selected {
            if row.type == "touch" {
                guard let id = row.id, let phase = row.phase else { throw Failure.invalid }
                // Window slicing may begin during an old gesture. Never export its tail.
                if try clock(row) < origin { continue }
                if phase == .began {
                    guard active[id] == nil else { throw Failure.incomplete }
                    active[id] = events.count
                    events.append(.init())
                }
                guard let index = active[id] else {
                    // A finger already down at the window's start has no exportable gesture.
                    if windowed { continue }
                    throw Failure.incomplete
                }
                guard let definition = definitions[row.layout ?? ""] else { throw Failure.missingLayout }
                used[definition.layoutHash] = definition
                let key = ResearchGeometry.keyID(row.key)
                let under = row.under.id
                for id in [key, under].compactMap({ $0 }) {
                    guard id == 255 || definition.keys.contains(where: { $0.id == id }) else { throw Failure.invalid }
                }
                let relative = try count(clock(row) - origin)
                if let last = events[index].touches.last, relative < last.tRelMs { throw Failure.invalid }
                events[index].touches.append(try .init(
                    phase: phase, x: coordinate(row.x), y: coordinate(row.y),
                    r: row.r.map { try count($0) }, tRelMs: relative, layoutHash: definition.layoutHash,
                    resolvedKeyId: key, underKeyId: under
                ))
                latest = index
                if phase == .ended || phase == .cancelled { active.removeValue(forKey: id) }
                guard events.count <= 200, events[index].touches.count <= 512, used.count <= 16 else { throw Failure.tooLarge }
            } else if row.type == "ui", row.action == "swipe_end" {
                guard let index = latest, events[index].touches.last?.phase == .ended else { continue }
                events[index].interaction = .swipe
                if let rank = row.chosenRank, let points = row.points,
                   let us = row.decode_us.map(Double.init) ?? row.ms.map({ $0 * 1000 }) {
                    events[index].swipe = try .init(pointCount: count(Double(points)), decodeUs: count(us), chosenRank: rank,
                                                    topScore: row.topScore.map { try coordinate($0) },
                                                    margin: row.margin.map { try coordinate($0) })
                }
                if let partner = row.partnerLanguage { language.partner = .init(log: partner) }
            } else if row.type == "edit", row.op == "autocorrect" {
                correction = nil
                if let index = latest, let edit = row.editDist, let key = row.keyDist,
                   let from = row.fromInDict, let to = row.toInDict {
                    events[index].autocorrect = try .init(
                        triggered: true, undone: false, editDist: count(Double(edit)), keyDist: count(Double(key)),
                        fromInDict: from, toInDict: to, decodeUs: row.decode_us.map { try count(Double($0)) }
                    )
                    correction = index
                }
            } else if row.type == "edit", row.op == "autocorrect_undo", let index = correction {
                events[index].autocorrect?.undone = true
                events[index].autocorrect?.revertedVia = row.revertedVia ?? .stripRevert
                correction = nil
            } else if row.type == "ui" {
                if row.action == "language_swipe" { via = .spaceSwipe }
                if row.action == "globe" { via = .globe }
                if row.action == "keyboard_language", try clock(row) >= origin {
                    let to = KeyboardTouchPayload.LanguageCode(log: row.language)
                    if currentLanguage != to {
                        language.switches.append(try .init(atRelMs: count(clock(row) - origin), via: via, to: to))
                        currentLanguage = to
                    }
                    via = .autoDetect
                }
            }
        }
        if windowed {
            let unfinished = Set(active.values)
            events = events.enumerated().filter { !unfinished.contains($0.offset) }.map(\.element)
            guard !events.isEmpty else { throw Failure.noTouches }
            let retainedLayouts = Set(events.flatMap(\.touches).map(\.layoutHash))
            used = used.filter { retainedLayouts.contains($0.key) }
        } else {
            guard active.isEmpty else { throw Failure.incomplete }
        }
        let result = KeyboardTouchPayload(device: options.device, language: language,
                                          layouts: used.values.sorted { $0.layoutHash < $1.layoutHash }, events: events)
        _ = try result.json()
        return result
    }

    static func clock(_ row: Row) throws -> Double {
        guard let value = row.ts ?? row.mt, value.isFinite else { throw Failure.invalid }
        return value
    }

    static func count(_ value: Double) throws -> Int {
        guard value.isFinite, value >= 0, value <= 9_007_199_254_740_991 else { throw Failure.invalid }
        return Int(floor(value + 0.5))
    }

    static func coordinate(_ value: Double?) throws -> Int {
        guard let value, value.isFinite else { throw Failure.invalid }
        // JavaScript Math.round rounds half toward positive infinity, including negatives.
        let n = floor(value + 0.5)
        guard n >= -32768, n <= 32767 else { throw Failure.invalid }
        return Int(n)
    }
}

private extension KeyedDecodingContainer {
    nonisolated func decode(_ type: ResearchSieve.UnderKey.Type, forKey key: Key) throws -> ResearchSieve.UnderKey {
        contains(key) ? try type.init(from: superDecoder(forKey: key)) : .init()
    }
}
#endif
