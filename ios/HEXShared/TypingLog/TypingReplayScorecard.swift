import CoreFoundation
import CoreGraphics
import Foundation

/// A local, zero-text replay scorecard over `Record typing logs` NDJSON
/// (`TypingLogSchema.version` 1): counts, autocorrect and LM buckets, and per-key touch
/// offsets, with no typed text, words, key order, timestamps, device names or app titles.
///
/// Feed it one or more day files, in order, and encode the result as JSON:
///
/// ```swift
/// var card = TypingReplayScorecard()
/// for day in TypingLogStore.days() { try card.ingest(contentsOf: day.url) }
/// let data = try card.jsonData()
/// ```
///
/// Per-key offsets `(dx, dy)` are the raw touch minus the centre of the key the engine
/// pressed, accumulated with Welford's numerically stable online update. They are grouped by
/// layout hash, keyboard width, orientation and handedness (the half of the keyboard the
/// finger landed in), so phones of different sizes and split layouts never blur together.
/// A key bucket with fewer than `minimumSamplesPerKey` samples is dropped, never emitted.
///
/// Only whitelisted numeric and enum fields are read from a line. Strings in the log
/// (`inserted`, `from`, `to`, `deleted`, `device`, `locale`, context, and every unknown
/// field) are never copied into the output; layout hashes must be 16 hex digits, key ids
/// must be one character or a known control key, and state names are mapped onto a fixed
/// set. Nothing is uploaded and nothing here changes what the keyboard logs.
nonisolated struct TypingReplayScorecard: Sendable, Encodable {
    static let schemaVersion = 1
    static let kind = "typing_replay_scorecard"

    /// The fewest samples a key may contribute to the scorecard. Smaller buckets are dropped.
    static let minimumSamplesPerKey = 5

    /// The order of the six numbers in every key bucket's `stats` array.
    static let keyStatNames = ["n", "meanDx", "meanDy", "varDx", "varDy", "covXy"]

    private var counts = Counts()
    private var autocorrect = AutocorrectCounts()
    private var lm = LMDiagnostics()
    private var adaptiveTouch = AdaptiveTouchCounts()
    private var swipe = SwipeCounts()
    private var availableMemory = Samples()
    private var layouts: [String: LayoutInfo] = [:]
    private var keyBuckets: [BucketID: [String: Bivariate]] = [:]
    private var ignoredLines = 0
    private var unresolvedTouches = 0

    init() {}

    // MARK: - Reading

    /// Reads every non-empty line in `ndjson`. Malformed lines are counted and skipped.
    mutating func ingest(ndjson: String) {
        for line in ndjson.split(separator: "\n", omittingEmptySubsequences: true) {
            ingest(line: String(line))
        }
    }

    /// Reads one line. A blank line or one that is not a JSON object is counted and skipped.
    mutating func ingest(line: String) {
        ingest(lineData: Data(line.utf8))
    }

    /// Streams a file in chunks, so a 64 MB day file never has to be held in memory.
    mutating func ingest(contentsOf url: URL) throws {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var residual = Data()
        while let chunk = try handle.read(upToCount: 1 << 20), !chunk.isEmpty {
            residual.append(chunk)
            while let newline = residual.firstIndex(of: 0x0A) {
                ingest(lineData: Data(residual[residual.startIndex..<newline]))
                residual.removeSubrange(residual.startIndex...newline)
            }
        }
        if !residual.isEmpty {
            ingest(lineData: residual)
        }
    }

    static func aggregate(ndjson: String) -> TypingReplayScorecard {
        var card = TypingReplayScorecard()
        card.ingest(ndjson: ndjson)
        return card
    }

    static func aggregate(contentsOf url: URL) throws -> TypingReplayScorecard {
        var card = TypingReplayScorecard()
        try card.ingest(contentsOf: url)
        return card
    }

    private mutating func ingest(lineData: Data) {
        guard !lineData.isEmpty else { return }
        guard let object = try? JSONSerialization.jsonObject(with: lineData),
              let row = object as? [String: Any] else {
            ignoredLines += 1
            return
        }
        // A future schema may rename or repurpose fields; this reads v1 only.
        if let version = Self.integer(row["v"]), version != Self.schemaVersion {
            ignoredLines += 1
            return
        }
        switch Self.string(row["type"]) {
        case "session_start": ingestSession(row)
        case "layout": ingestLayout(row)
        case "touch": ingestTouch(row)
        case "edit": ingestEdit(row)
        case "ui": ingestUI(row)
        default: break
        }
    }

    // MARK: - Sessions

    private mutating func ingestSession(_ row: [String: Any]) {
        // The dictation bar logs `bar` sessions but never touches; they are not typing.
        if let surface = Self.string(row["surface"]), surface != "full" { return }
        counts.sessions += 1
        guard let settings = row["settings"] as? [String: Any] else { return }
        if Self.bool(settings["adaptiveTouch"]) == true { adaptiveTouch.enabledSessions += 1 }
        if Self.bool(settings["adaptiveTouchActive"]) == true { adaptiveTouch.activeSessions += 1 }
        if Self.bool(settings["adaptiveTouchHitTest"]) == true { adaptiveTouch.hitTestSessions += 1 }
        if let state = Self.string(settings["smartContextState"]) {
            lm.smartContextState[Self.smartContextState(state), default: 0] += 1
        }
        if let megabytes = Self.number(settings["keyboardAvailMB"]) {
            availableMemory.add(megabytes)
        }
    }

    // MARK: - Layouts

    private mutating func ingestLayout(_ row: [String: Any]) {
        guard let hash = Self.layoutHash(row["hash"]) else { return }
        if layouts[hash] == nil {
            counts.layouts += 1
            layouts[hash] = LayoutInfo()
        }
        if let width = Self.number(row["width"]), width > 0, width.isFinite {
            layouts[hash]?.width = width
        }
        if let orientation = Self.orientation(row["orientation"]) {
            layouts[hash]?.orientation = orientation
        }
        guard let keys = row["keys"] as? [[String: Any]] else { return }
        for key in keys {
            guard let id = Self.keyID(key["id"]), let frame = Self.rect(key["frame"]) else { continue }
            layouts[hash]?.centres[id] = CGPoint(x: frame.midX, y: frame.midY)
        }
    }

    // MARK: - Touches

    private mutating func ingestTouch(_ row: [String: Any]) {
        guard Self.string(row["phase"]) == "began",
              let key = Self.keyID(row["key"]) else { return }
        counts.keystrokes += 1
        // A strip touch resolved to the key below has a point outside the keys; its offset
        // would describe the strip, not the key.
        if row.keys.contains("under"), row["under"] is NSNull { return }
        guard let hash = Self.layoutHash(row["layout"]),
              let layout = layouts[hash],
              let width = layout.width,
              let orientation = layout.orientation,
              let x = Self.number(row["x"]),
              let y = Self.number(row["y"]),
              x.isFinite, y.isFinite, abs(x) < 100_000, abs(y) < 100_000 else {
            unresolvedTouches += 1
            return
        }
        let hand = x < width / 2 ? "left" : "right"
        let bucket = BucketID(layout: hash, width: Int(width.rounded()), orientation: orientation, hand: hand)
        keyBuckets[bucket, default: [:]][key, default: Bivariate()].add(x: x, y: y)
    }

    // MARK: - Edits

    private mutating func ingestEdit(_ row: [String: Any]) {
        guard let op = Self.string(row["op"]) else { return }
        let inserted = Self.string(row["inserted"])
        if Self.finishesWord(inserted) { counts.words += 1 }

        switch op {
        case "autocorrect":
            if let state = Self.string(row["lm_state"]) {
                lm.state[Self.lmState(state), default: 0] += 1
            }
            if let milliseconds = Self.number(row["lm_ms"]), milliseconds.isFinite, milliseconds >= 0 {
                lm.prefetchMS.add(milliseconds)
            }
            if let delta = Self.number(row["lm_delta"]), delta.isFinite {
                lm.deltaLogProb.add(delta)
            }
            if Self.bool(row["lm_changed_pick"]) == true { lm.changedPick += 1 }

            let source = Self.string(row["src"])
            if source == "context_model" {
                autocorrect.retroactiveAccepted += 1
            } else if Self.bool(row["textReplacement"]) == true {
                autocorrect.textReplacement += 1
            } else {
                autocorrect.triggered += 1
                if let distance = Self.integer(row["editDist"]), distance >= 0 {
                    autocorrect.editDist[Self.distanceBucket(distance), default: 0] += 1
                }
                if let distance = Self.integer(row["keyDist"]), distance >= 0 {
                    autocorrect.keyDist[Self.distanceBucket(distance), default: 0] += 1
                }
            }
        case "autocorrect_undo":
            let source = Self.revertSource(Self.string(row["src"]) ?? Self.string(row["revertedVia"]))
            autocorrect.undone[source, default: 0] += 1
            if source == "backspace" { autocorrect.retroactiveUndone += 1 }
        case "insert":
            if Self.string(row["src"]) == "swipe",
               let microseconds = Self.number(row["decode_us"]), microseconds.isFinite, microseconds >= 0 {
                swipe.decodeUs.add(microseconds)
            }
        default: break
        }
    }

    // MARK: - UI

    private mutating func ingestUI(_ row: [String: Any]) {
        guard Self.string(row["action"]) == "swipe_end" else { return }
        counts.swipes += 1
        if let rank = Self.integer(row["chosenRank"]), (1...4).contains(rank) {
            swipe.chosenRank[String(rank), default: 0] += 1
        } else if Self.string(row["chosenRank"]) == "miss" {
            swipe.chosenRank["miss", default: 0] += 1
        } else {
            swipe.chosenRank["other", default: 0] += 1
        }
        // Older rows carry only `ms`; the swipe's insert row carries `decode_us` in
        // microseconds. Both are the same decode, so only one is used for the percentiles.
        if let milliseconds = Self.number(row["ms"]), milliseconds.isFinite, milliseconds >= 0 {
            swipe.legacyMS.add(milliseconds * 1000)
        }
    }

    // MARK: - Output

    func jsonData() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(self)
    }

    func jsonString() throws -> String {
        String(decoding: try jsonData(), as: UTF8.self)
    }

    private enum CodingKeys: String, CodingKey {
        case schemaVersion, kind, keyStats, counts, autocorrect, lm, adaptiveTouch, swipe, memory
        case keys, ignoredLines, unresolvedTouches, droppedKeys
    }

    func encode(to encoder: Encoder) throws {
        var root = encoder.container(keyedBy: CodingKeys.self)
        try root.encode(Self.schemaVersion, forKey: .schemaVersion)
        try root.encode(Self.kind, forKey: .kind)
        try root.encode(Self.keyStatNames, forKey: .keyStats)
        try root.encode(CountsOut(counts), forKey: .counts)
        try root.encode(AutocorrectOut(autocorrect), forKey: .autocorrect)
        try root.encode(LMOut(lm), forKey: .lm)
        try root.encode(AdaptiveTouchOut(adaptiveTouch), forKey: .adaptiveTouch)
        try root.encode(SwipeOut(swipe), forKey: .swipe)
        try root.encode(MemoryOut(availableMemory.summary()), forKey: .memory)
        var dropped = 0
        try root.encode(buckets(droppedKeys: &dropped), forKey: .keys)
        try root.encode(dropped, forKey: .droppedKeys)
        try root.encode(ignoredLines, forKey: .ignoredLines)
        try root.encode(unresolvedTouches, forKey: .unresolvedTouches)
    }

    private func buckets(droppedKeys: inout Int) -> [BucketOut] {
        var out: [BucketOut] = []
        for (bucket, keys) in keyBuckets {
            guard let layout = layouts[bucket.layout] else {
                droppedKeys += keys.count
                continue
            }
            var stats: [String: KeyStatsOut] = [:]
            for (key, sample) in keys {
                guard let centre = layout.centres[key], let summary = sample.summary(centre: centre) else {
                    droppedKeys += 1
                    continue
                }
                stats[key] = summary
            }
            guard !stats.isEmpty else { continue }
            out.append(BucketOut(
                layout: bucket.layout, width: bucket.width,
                orientation: bucket.orientation, hand: bucket.hand, stats: stats
            ))
        }
        out.sort {
            ($0.layout, $0.width, $0.orientation, $0.hand) <
                ($1.layout, $1.width, $1.orientation, $1.hand)
        }
        return out
    }

    // MARK: - Reading row values

    private static func string(_ value: Any?) -> String? { value as? String }

    private static func number(_ value: Any?) -> Double? {
        // `NSNumber` bridges `0` and `1` to `Bool`; ask CoreFoundation what it really is.
        guard let number = value as? NSNumber,
              CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        let double = number.doubleValue
        return double.isFinite ? double : nil
    }

    private static func integer(_ value: Any?) -> Int? {
        guard let double = number(value), abs(double) < 9e15, double.rounded() == double else { return nil }
        return Int(double)
    }

    private static func bool(_ value: Any?) -> Bool? {
        guard let number = value as? NSNumber,
              CFGetTypeID(number) == CFBooleanGetTypeID() else { return nil }
        return number.boolValue
    }

    private static func rect(_ value: Any?) -> CGRect? {
        guard let values = value as? [Any], values.count == 4,
              let x = number(values[0]), let y = number(values[1]),
              let width = number(values[2]), let height = number(values[3]) else { return nil }
        return CGRect(x: x, y: y, width: width, height: height)
    }

    /// 16 hex digits, as `TypingLogger.hash` writes it. Anything else is never emitted.
    private static func layoutHash(_ value: Any?) -> String? {
        guard let text = string(value), text.count == 16, text.allSatisfy(\.isHexDigit) else { return nil }
        return text
    }

    private static let controlKeyIDs: Set<String> = [
        "shift", "delete", "space", "return", "hex", "globe", "emoji", "dismiss",
        "layer:letters", "layer:numbers", "layer:symbols",
    ]

    /// A logged key id: one character, or a word from `TypingLogger.keyID`. Arbitrary prose
    /// is rejected rather than copied into the scorecard.
    private static func keyID(_ value: Any?) -> String? {
        guard let text = string(value) else { return nil }
        if controlKeyIDs.contains(text) { return text }
        let lowered = text.lowercased()
        guard lowered.count == 1,
              let scalar = lowered.unicodeScalars.first,
              scalar.value >= 0x20, !scalar.properties.isWhitespace else { return nil }
        return lowered
    }

    private static func orientation(_ value: Any?) -> String? {
        switch string(value) {
        case "portrait": "portrait"
        case "landscape": "landscape"
        default: nil
        }
    }

    private static func distanceBucket(_ distance: Int) -> String {
        distance >= 4 ? "4plus" : String(distance)
    }

    private static func revertSource(_ value: String?) -> String {
        switch value {
        case "strip": "strip"
        case "backspace_retroactive": "backspace"
        case "retype": "retype"
        default: "other"
        }
    }

    private static let smartContextStates: Set<String> = [
        "loaded", "loading", "unloaded", "yielded", "ineligible", "notInstalled",
        "shortOfMemory", "memoryWarning", "notOnNeuralEngine", "loadFailed", "loadInterrupted",
    ]

    private static func smartContextState(_ value: String) -> String {
        smartContextStates.contains(value) ? value : "other"
    }

    private static let lmStates: Set<String> = [
        "off", "unloaded", "word0", "stale", "not_ready", "multi_token", "hit",
    ]

    private static func lmState(_ value: String) -> String {
        lmStates.contains(value) ? value : "other"
    }

    private static func finishesWord(_ inserted: String?) -> Bool {
        guard let inserted else { return false }
        return inserted.hasSuffix(" ") || inserted.hasSuffix("\n")
    }
}

// MARK: - Aggregate state

private struct Counts {
    var sessions = 0
    var keystrokes = 0
    var words = 0
    var swipes = 0
    var layouts = 0
}

private struct AutocorrectCounts {
    var triggered = 0
    var undone: [String: Int] = [:]
    var editDist: [String: Int] = [:]
    var keyDist: [String: Int] = [:]
    var retroactiveAccepted = 0
    var retroactiveUndone = 0
    var textReplacement = 0
}

private struct LMDiagnostics {
    var smartContextState: [String: Int] = [:]
    var state: [String: Int] = [:]
    var prefetchMS = Samples()
    var deltaLogProb = Samples()
    var changedPick = 0
}

private struct AdaptiveTouchCounts {
    var enabledSessions = 0
    var activeSessions = 0
    var hitTestSessions = 0
}

private struct SwipeCounts {
    var chosenRank: [String: Int] = [:]
    var decodeUs = Samples()
    var legacyMS = Samples()
}

private struct LayoutInfo {
    var width: Double?
    var orientation: String?
    var centres: [String: CGPoint] = [:]
}

private struct BucketID: Hashable {
    let layout: String
    let width: Int
    let orientation: String
    let hand: String
}

/// Bivariate Welford: count, means, and the centred sums of squares and cross-products.
private struct Bivariate {
    var n = 0
    var meanX = 0.0
    var meanY = 0.0
    var m2X = 0.0
    var m2Y = 0.0
    var m2XY = 0.0

    mutating func add(x: Double, y: Double) {
        n += 1
        let dx = x - meanX
        meanX += dx / Double(n)
        let dy = y - meanY
        meanY += dy / Double(n)
        m2X += dx * (x - meanX)
        m2Y += dy * (y - meanY)
        m2XY += dx * (y - meanY)
    }

    /// Offsets from the key's centre and sample variance/covariance, or nil under the
    /// privacy floor.
    func summary(centre: CGPoint) -> KeyStatsOut? {
        guard n >= TypingReplayScorecard.minimumSamplesPerKey, n > 1 else { return nil }
        let degrees = Double(n - 1)
        return KeyStatsOut(
            n: n,
            meanDx: meanX - Double(centre.x),
            meanDy: meanY - Double(centre.y),
            varDx: m2X / degrees,
            varDy: m2Y / degrees,
            covXy: m2XY / degrees
        )
    }
}

/// Exact percentile samples. P50/P95 use the nearest rank: the value at
/// `ceil(p * n)`, clamped.
private struct Samples {
    private var values: [Double] = []

    mutating func add(_ value: Double) {
        guard value.isFinite else { return }
        values.append(value)
    }

    var isEmpty: Bool { values.isEmpty }

    func summary() -> SampleSummary {
        guard !values.isEmpty else { return SampleSummary(n: 0) }
        let sorted = values.sorted()
        return SampleSummary(
            n: sorted.count,
            mean: sorted.reduce(0, +) / Double(sorted.count),
            p50: Self.percentile(sorted, 0.50),
            p95: Self.percentile(sorted, 0.95)
        )
    }

    private static func percentile(_ sorted: [Double], _ fraction: Double) -> Double {
        let rank = Int((fraction * Double(sorted.count)).rounded(.up))
        return sorted[max(0, min(sorted.count - 1, rank - 1))]
    }
}

// MARK: - Output

private struct SampleSummary {
    let n: Int
    var mean: Double?
    var p50: Double?
    var p95: Double?
}

private struct CountsOut: Encodable {
    let sessions: Int
    let keystrokes: Int
    let words: Int
    let swipes: Int
    let layouts: Int

    init(_ counts: Counts) {
        sessions = counts.sessions
        keystrokes = counts.keystrokes
        words = counts.words
        swipes = counts.swipes
        layouts = counts.layouts
    }
}

private struct RetroactiveOut: Encodable {
    let accepted: Int
    let undone: Int
}

private struct AutocorrectOut: Encodable {
    let triggered: Int
    let undone: [String: Int]
    let editDist: [String: Int]
    let keyDist: [String: Int]
    let retroactiveT1: RetroactiveOut
    let textReplacement: Int

    init(_ counts: AutocorrectCounts) {
        triggered = counts.triggered
        undone = counts.undone
        editDist = counts.editDist
        keyDist = counts.keyDist
        retroactiveT1 = RetroactiveOut(accepted: counts.retroactiveAccepted, undone: counts.retroactiveUndone)
        textReplacement = counts.textReplacement
    }
}

private struct SampleSummaryOut: Encodable {
    let n: Int
    let mean: Decimal?
    let p50: Decimal?
    let p95: Decimal?

    init(_ summary: SampleSummary, places: Int) {
        n = summary.n
        mean = summary.mean.map { fixed($0, places: places) }
        p50 = summary.p50.map { fixed($0, places: places) }
        p95 = summary.p95.map { fixed($0, places: places) }
    }

    enum CodingKeys: String, CodingKey { case n, mean, p50, p95 }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(n, forKey: .n)
        try container.encodeIfPresent(mean, forKey: .mean)
        try container.encodeIfPresent(p50, forKey: .p50)
        try container.encodeIfPresent(p95, forKey: .p95)
    }
}

private struct LMOut: Encodable {
    let smartContextState: [String: Int]
    let state: [String: Int]
    let prefetchMS: SampleSummaryOut
    let deltaLogProb: SampleSummaryOut
    let changedPick: Int

    init(_ diagnostics: LMDiagnostics) {
        smartContextState = diagnostics.smartContextState
        state = diagnostics.state
        prefetchMS = SampleSummaryOut(diagnostics.prefetchMS.summary(), places: 2)
        deltaLogProb = SampleSummaryOut(diagnostics.deltaLogProb.summary(), places: 3)
        changedPick = diagnostics.changedPick
    }
}

private struct AdaptiveTouchOut: Encodable {
    let enabledSessions: Int
    let activeSessions: Int
    let hitTestSessions: Int

    init(_ counts: AdaptiveTouchCounts) {
        enabledSessions = counts.enabledSessions
        activeSessions = counts.activeSessions
        hitTestSessions = counts.hitTestSessions
    }
}

private struct SwipeOut: Encodable {
    let chosenRank: [String: Int]
    let decodeUs: SampleSummaryOut

    init(_ counts: SwipeCounts) {
        chosenRank = counts.chosenRank
        // Current logs time the swipe's insert row; very old ones only have `ms`.
        decodeUs = SampleSummaryOut(
            (counts.decodeUs.isEmpty ? counts.legacyMS : counts.decodeUs).summary(),
            places: 0
        )
    }
}

private struct MemoryOut: Encodable {
    let availMB: SampleSummaryOut

    init(_ summary: SampleSummary) {
        availMB = SampleSummaryOut(summary, places: 0)
    }
}

/// Six numbers in `TypingReplayScorecard.keyStatNames` order: `n`, `meanDx`, `meanDy`,
/// `varDx`, `varDy`, `covXy`.
private struct KeyStatsOut: Encodable {
    let n: Int
    let meanDx: Double
    let meanDy: Double
    let varDx: Double
    let varDy: Double
    let covXy: Double

    func encode(to encoder: Encoder) throws {
        var container = encoder.unkeyedContainer()
        try container.encode(n)
        try container.encode(fixed(meanDx, places: 2))
        try container.encode(fixed(meanDy, places: 2))
        try container.encode(fixed(varDx, places: 2))
        try container.encode(fixed(varDy, places: 2))
        try container.encode(fixed(covXy, places: 2))
    }
}

private struct BucketOut: Encodable {
    let layout: String
    let width: Int
    let orientation: String
    let hand: String
    let stats: [String: KeyStatsOut]
}

/// A fixed-point `Decimal` so the JSON has `0.42`, never `0.41999999999999998`,
/// and never `-0`.
private func fixed(_ value: Double, places: Int) -> Decimal {
    guard value.isFinite else { return 0 }
    var scale = 1.0
    for _ in 0..<max(0, places) { scale *= 10 }
    let units = (value * scale).rounded()
    guard abs(units) < 9e15 else { return Decimal(value) }
    return Decimal(Int64(units)) / Decimal(Int64(scale))
}
