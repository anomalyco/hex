import CoreGraphics
import Foundation

/// Experiment (Swipe typing): reads a finger's path across the letter keys as a word.
///
/// A shape-matching decoder after SHARK2 (Kristensson and Zhai, 2004) and the template
/// matching of Gboard's published gesture decoders, written for Hex:
/// 1. The path is resampled to evenly spaced points in key pitches (a key's width plus a
///    gap across, a row's height plus a gap down), after collapsing any single-key double-letter
///    micro-loops into `RepeatSite` markers.
/// 2. Words come from the typing model's word list, which is sorted letter by letter: the
///    words starting on a key near where the finger went down are one range of it per
///    letter. Of those, only words ending on a key near where it lifted, with every key near
///    the path and an ideal path about as long, are scored.
/// 3. Each is scored on where its ideal path runs against the gesture (location: a quick
///    point-by-point pass, then dynamic time warping for the best few), on its shape alone,
///    on how near the finger went down and lifted to its first and last keys, and on any
///    double-letter loop or key-hold evidence matching repeated letters in the word;
/// 4. the best few also on how their keys account for where the finger turned and where it
///    slowed (`Evidence`, from the touches' times),
/// 5. and weighed with the model's frequency of the word after the word before.
///
/// Each swipe reads the memory-mapped model in place (`TypingDecoderModel.withCodes`),
/// keeping only a compact bitset for blocked/overridden word indices.
nonisolated struct SwipeDecoder: Sendable {
    /// Tuned on synthetic swipes of the autocorrect benchmark's held-out dev sentences and
    /// mined sets of words that share a path (experiment folder 2026-11-20-hex-swipe-typing).
    struct Parameters: Equatable, Sendable {
        /// Points the gesture and each word's ideal path are resampled to.
        var samples = 32
        /// Keys within these radii (in pitches) of touch-down and lift may start or end a word.
        var startRadius = 1.6
        var endRadius = 2.1
        var maxStartKeys = 4
        var maxEndKeys = 8
        /// Every key of a word passes at most this far from the path (pitches).
        var nearRadius = 1.5
        /// How much shorter or longer than the gesture a word's ideal path may be.
        var minLengthRatio = 0.4
        var maxLengthRatio = 1.8
        /// Mixture of tight and stray spreads (in pitches) at the start and end keys.
        var startSigma = 0.3
        var endSigma = 0.3
        var startStraySigma = 0.8
        var endStraySigma = 0.9
        var stray = 0.25
        /// Nats per mean squared pitch between paths, and per mean squared unit-box shape distance.
        var locationWeight = 30.0
        var shapeWeight = 60.0
        /// Weight of -ln P(word | word before).
        var lmWeight = 1.0
        /// Best quick-pass words re-scored with DTW alignment and turn/pause evidence.
        var shortlist = 80
        var prefilter = 1500
        /// Fractional DTW Sakoe-Chiba band width.
        var band = 0.1
        /// Shortest path read as a swipe (pitches).
        var minimumLength = 0.6
        /// Penalty when a contraction's head word never follows the previous word in bigrams.
        var contractionMissingPair = 3.0
        /// Nats subtracted when a repeated letter in the word matches a double-letter loop or
        /// deliberate hold on that key ("too" vs "to", "off" vs "of", "poll" vs "pool").
        var repeatBonus = 6.0

        // Turn and pause evidence parameters (SwipeDecoder+Gesture.swift).
        var evidenceStep = 0.1
        var turnWindow = 0.2
        var turnFrom = 35.0
        var turnFull = 120.0
        var dwellWindow = 0.1
        var dwellFrom = 1.3
        var dwellFull = 4.0
        var evidenceFloor = 0.1
        var evidenceSpacing = 0.8
        var evidenceGuard = 0.7
        var evidenceSigma = 0.35
        var evidenceReach = 1.4
        var unexplainedCost = 6.0
        var straightKeyCost = 2.5
        var cornerKeyCost = 2.0
        var straightAngle = 20.0

        func cost(_ squared: Double, sigma: Double, stray strayingSigma: Double) -> Double {
            let near = (1 - stray) / (sigma * sigma)
            let far = stray / (strayingSigma * strayingSigma)
            let density = near * exp(-squared / (2 * sigma * sigma)) + far * exp(-squared / (2 * strayingSigma * strayingSigma))
            return log((near + far) / max(density, .leastNormalMagnitude))
        }
    }

    static let contractionCost = 7.5

    static func costOfContraction(_ word: String, base: Double = contractionCost) -> Double {
        let lower = word.lowercased()
        if commonestContractions.contains(lower) { return base - 1.5 }
        if commonContractions.contains(lower) { return base }
        return base + 2
    }

    private static let commonestContractions: Set<String> = [
        "i'm", "don't", "it's", "i'll", "can't", "that's", "didn't", "you're", "i've", "doesn't",
    ]
    private static let commonContractions: Set<String> = [
        "isn't", "there's", "let's", "won't", "what's", "he's", "she's", "wasn't", "i'd", "we're",
        "they're", "haven't", "couldn't", "wouldn't", "aren't", "you'll", "we'll", "shouldn't", "you've",
    ]
    static let ownWordCost = 11.0

    struct Candidate: Equatable, Sendable {
        var text: String
        var cost: Double
    }

    struct Reading: Equatable, Sendable {
        var candidates: [Candidate]
        var scored: Int
    }

    struct ExtraWords: Sendable {
        private(set) var codes: [[UInt8]] = []
        private(set) var texts: [String] = []
        private(set) var costs: [Double] = []
        private(set) var modelIndex: [Int?] = []
        private(set) var heads: [Int?] = []

        init() {}

        init(_ words: [String], cost: Double, model: TypingDecoderModel) {
            add(words, cost: cost, model: model)
        }

        init(_ words: [String], cost: (String) -> Double, model: TypingDecoderModel) {
            add(words, cost: cost, model: model)
        }

        var isEmpty: Bool { texts.isEmpty }
        var count: Int { texts.count }

        mutating func add(_ words: [String], cost: Double, model: TypingDecoderModel) {
            add(words, cost: { _ in cost }, model: model)
        }

        mutating func add(_ words: [String], cost: (String) -> Double, model: TypingDecoderModel, contractions: Bool = false) {
            var seen = Set(codes)
            for word in words {
                guard word.count >= 2, let encoded = model.encode(word.lowercased()), seen.insert(encoded).inserted else { continue }
                codes.append(encoded)
                texts.append(word)
                costs.append(cost(word))
                modelIndex.append(model.index(ofCodes: encoded))
                heads.append(contractions ? Self.head(of: word.lowercased()).flatMap { model.index(of: $0) } : nil)
            }
        }

        static func head(of contraction: String) -> String? {
            if contraction.hasSuffix("n't") { return String(contraction.dropLast(3)) }
            guard let apostrophe = contraction.firstIndex(of: "'") else { return nil }
            return String(contraction[..<apostrophe])
        }
    }

    let model: TypingDecoderModel
    var parameters: Parameters
    var neverSuggest = TypingDecoder.NeverSuggest() {
        didSet { rebuildSkipBits() }
    }
    var extraWords = ExtraWords() {
        didSet { rebuildSkipBits() }
    }
    /// Bitset over `0..<model.wordCount` marking words in `neverSuggest.words` or overridden
    /// by `extraWords` (~12.5 KB for 100k words), avoiding 60,000 Set hash lookups per swipe.
    private var skipBits: [UInt64] = []

    init(model: TypingDecoderModel, parameters: Parameters = Parameters()) {
        self.model = model
        self.parameters = parameters
    }

    private mutating func rebuildSkipBits() {
        let hasModelExtras = extraWords.modelIndex.contains { $0 != nil }
        guard !neverSuggest.words.isEmpty || hasModelExtras else {
            skipBits = []
            return
        }
        var bits = [UInt64](repeating: 0, count: (model.wordCount + 63) >> 6)
        for idx in neverSuggest.words where idx >= 0 && idx < model.wordCount {
            bits[idx >> 6] |= 1 &<< UInt64(idx & 63)
        }
        for case let idx? in extraWords.modelIndex where idx >= 0 && idx < model.wordCount {
            bits[idx >> 6] |= 1 &<< UInt64(idx & 63)
        }
        skipBits = bits
    }

    func decode(_ path: [CGPoint], times: [TimeInterval]? = nil, keys: TypingDecoder.Keys, previous: String? = nil, limit: Int = 4) -> [Candidate] {
        read(path, times: times, keys: keys, previous: previous, limit: limit).candidates
    }

    func read(_ path: [CGPoint], times: [TimeInterval]? = nil, keys: TypingDecoder.Keys, previous: String? = nil, limit: Int = 4) -> Reading {
        let p = parameters
        let none = Reading(candidates: [], scored: 0)
        let pitch = Vec(x: Double(keys.pitch.width), y: Double(keys.pitch.height))
        guard pitch.x > 0, pitch.y > 0, path.count >= 2, limit > 0, p.samples >= 4 else { return none }
        let grid = KeyGrid(keys, model: model, pitch: pitch)
        let keyCount = grid.centres.count
        guard keyCount >= 2, keyCount <= 64 else { return none }
        guard let gesture = Gesture(path, times: times, pitch: pitch, parameters: p), gesture.length >= p.minimumLength,
              let start = gesture.raw.first, let end = gesture.raw.last else { return none }

        let near = grid.centres.map { Self.distance(from: $0, toPolyline: gesture.raw) }
        let nearSq = near.map { $0 * $0 }
        var activeKey = grid.keyOfCode
        for code in activeKey.indices {
            let k = Int(activeKey[code])
            if k >= 0, near[k] > p.nearRadius { activeKey[code] = KeyGrid.missing }
        }

        var startCost = [Double](repeating: .infinity, count: keyCount)
        var endCost = [Double](repeating: .infinity, count: keyCount)
        let starts = Self.nearest(grid.centres, to: start, radius: p.startRadius, limit: p.maxStartKeys)
        for (k, squared) in starts { startCost[k] = p.cost(squared, sigma: p.startSigma, stray: p.startStraySigma) }
        var endMask: UInt64 = 0
        for (k, squared) in Self.nearest(grid.centres, to: end, radius: p.endRadius, limit: p.maxEndKeys) {
            endCost[k] = p.cost(squared, sigma: p.endSigma, stray: p.endStraySigma)
            endMask |= 1 &<< UInt64(k)
        }
        guard !starts.isEmpty, endMask != 0 else { return none }

        var words: [Int32] = []
        var offsets: [Int32] = [0]
        var lengths: [Double] = []
        var sequence: [UInt8] = []
        var repeatMasks: [UInt64] = []
        var nearness: [Double] = []
        words.reserveCapacity(512)
        offsets.reserveCapacity(513)
        lengths.reserveCapacity(512)
        sequence.reserveCapacity(2048)
        repeatMasks.reserveCapacity(512)
        nearness.reserveCapacity(512)
        var scratch = [UInt8](repeating: 0, count: 64)
        let minLen = gesture.length * p.minLengthRatio
        let maxLen = gesture.length * p.maxLengthRatio

        activeKey.withUnsafeBufferPointer { keyMap in
            grid.distances.withUnsafeBufferPointer { distTable in
                nearSq.withUnsafeBufferPointer { nearSqBuf in
                    scratch.withUnsafeMutableBufferPointer { scratchBuf in
                        @inline(__always)
                        func considerBytes(_ ptr: UnsafePointer<UInt8>, count byteCount: Int, id: Int) {
                            guard byteCount >= 2 else { return }
                            var j = byteCount - 1
                            while j > 0, keyMap[Int(ptr[j])] == KeyGrid.skip { j -= 1 }
                            guard j > 0 else { return }
                            let endKey = Int(keyMap[Int(ptr[j])])
                            guard endKey >= 0, (endMask & (1 &<< UInt64(endKey))) != 0 else { return }
                            var vCount = 0
                            var last = -1
                            var length = 0.0
                            var squares = 0.0
                            var repMask: UInt64 = 0
                            for idx in 0..<byteCount {
                                let k = Int(keyMap[Int(ptr[idx])])
                                if k < 0 {
                                    if k == Int(KeyGrid.skip) { continue }
                                    return
                                }
                                if k == last {
                                    repMask |= 1 &<< UInt64(vCount - 1)
                                    continue
                                }
                                guard vCount < 64 else { return }
                                if last >= 0 {
                                    length += distTable[last * keyCount + k]
                                    if length > maxLen { return }
                                }
                                squares += nearSqBuf[k]
                                scratchBuf[vCount] = UInt8(k)
                                vCount += 1
                                last = k
                            }
                            guard vCount >= 2, length >= minLen, startCost[Int(scratchBuf[0])].isFinite else { return }
                            sequence.append(contentsOf: UnsafeBufferPointer(start: scratchBuf.baseAddress, count: vCount))
                            words.append(Int32(id))
                            lengths.append(length)
                            offsets.append(Int32(sequence.count))
                            repeatMasks.append(repMask)
                            nearness.append(squares / Double(vCount))
                        }

                        skipBits.withUnsafeBufferPointer { skipBuf in
                            let hasSkips = !skipBuf.isEmpty
                            for (s, _) in starts where near[s] <= p.nearRadius {
                                for code in grid.codesOfKey[s] {
                                    let (lo, hi) = model.narrow(0, model.wordCount, depth: 0, byte: Int(code))
                                    guard lo < hi else { continue }
                                    for i in lo..<hi {
                                        if hasSkips, (skipBuf[i >> 6] & (1 &<< UInt64(i & 63))) != 0 { continue }
                                        model.withCodes(i) { rawBuf in
                                            guard let base = rawBuf.baseAddress else { return }
                                            considerBytes(base.assumingMemoryBound(to: UInt8.self), count: rawBuf.count, id: i)
                                        }
                                    }
                                }
                            }
                        }

                        for n in 0..<extraWords.count {
                            extraWords.codes[n].withUnsafeBufferPointer { buf in
                                guard let base = buf.baseAddress else { return }
                                considerBytes(base, count: buf.count, id: -1 - n)
                            }
                        }
                    }
                }
            }
        }
        guard !words.isEmpty else { return none }

        let n = p.samples
        var template = [Vec](repeating: Vec(x: 0, y: 0), count: n)
        var vertices = [Vec](repeating: Vec(x: 0, y: 0), count: 64)
        var segLengths = [Double](repeating: 0, count: 64)
        var dtwA = [Double](repeating: 0, count: n)
        var dtwB = [Double](repeating: 0, count: n)
        var evA = [Double](repeating: 0, count: gesture.evidence.count + 1)
        var evB = [Double](repeating: 0, count: gesture.evidence.count + 1)
        let bandWidth = max(1, Int(p.band * Double(n)))

        let gPoints = gesture.points
        let gShape = gesture.shape
        let gCentres = grid.centres
        let gDistances = grid.distances
        func spatial(_ c: Int, aligned: Bool) -> Double {
            let from = Int(offsets[c]), to = Int(offsets[c + 1])
            let m = to - from
            let firstKey = Int(sequence[from])
            let lastKey = Int(sequence[to - 1])
            return vertices.withUnsafeMutableBufferPointer { vBuf in
                segLengths.withUnsafeMutableBufferPointer { sBuf in
                    template.withUnsafeMutableBufferPointer { tBuf in
                        var prevKey = firstKey
                        vBuf[0] = gCentres[prevKey]
                        for idx in 1..<m {
                            let k = Int(sequence[from + idx])
                            vBuf[idx] = gCentres[k]
                            sBuf[idx - 1] = gDistances[prevKey * keyCount + k]
                            prevKey = k
                        }
                        Self.resamplePtr(vBuf.baseAddress!, spans: sBuf.baseAddress!, count: m, samples: n, length: lengths[c], out: tBuf.baseAddress!)
                        let location: Double = aligned
                            ? gPoints.withUnsafeBufferPointer { gp in
                                dtwA.withUnsafeMutableBufferPointer { r0 in
                                    dtwB.withUnsafeMutableBufferPointer { r1 in
                                        Self.warpedPtr(gp.baseAddress!, tBuf.baseAddress!, count: n, band: bandWidth, r0: r0.baseAddress!, r1: r1.baseAddress!)
                                    }
                                }
                            }
                            : gPoints.withUnsafeBufferPointer { gp in
                                Self.msdPtr(gp.baseAddress!, tBuf.baseAddress!, count: n)
                            }
                        let shape = gShape.withUnsafeBufferPointer { gs in
                            Self.shapePtr(gs.baseAddress!, tBuf.baseAddress!, count: n)
                        }
                        let evidence = aligned
                            ? Self.evidenceCost(vBuf.baseAddress!, count: m, gesture: gesture, parameters: p, rowA: &evA, rowB: &evB)
                            : 0
                        let repeatCredit = (repeatMasks[c] != 0 && !gesture.repeats.isEmpty)
                            ? Self.repeatBonus(vBuf.baseAddress!, count: m, mask: repeatMasks[c], repeats: gesture.repeats, bonus: p.repeatBonus)
                            : 0
                        return startCost[firstKey] + endCost[lastKey]
                            + p.locationWeight * location + p.shapeWeight * shape + evidence - repeatCredit
                    }
                }
            }
        }

        var pool = Array(words.indices)
        if pool.count > p.prefilter {
            let rough = pool.map { c -> Double in
                let from = Int(offsets[c]), to = Int(offsets[c + 1])
                return startCost[Int(sequence[from])] + endCost[Int(sequence[to - 1])]
                    + p.locationWeight * nearness[c] + p.lmWeight * lmCost(Int(words[c]), after: nil)
            }
            pool.sort { rough[$0] < rough[$1] }
            pool.removeLast(pool.count - p.prefilter)
        }

        let keepCount = max(limit, p.shortlist)
        var topQuick: [(candidate: Int, cost: Double)] = []
        topQuick.reserveCapacity(min(pool.count, keepCount + 1))
        var worstQuick = Double.infinity
        for c in pool {
            let cost = spatial(c, aligned: false) + p.lmWeight * lmCost(Int(words[c]), after: nil)
            if topQuick.count == keepCount && cost >= worstQuick { continue }
            let insertAt = topQuick.firstIndex { cost < $0.cost } ?? topQuick.count
            topQuick.insert((c, cost), at: insertAt)
            if topQuick.count > keepCount { topQuick.removeLast() }
            if topQuick.count == keepCount { worstQuick = topQuick[keepCount - 1].cost }
        }

        let previousWord = previous.flatMap { model.index(of: $0.lowercased()) }
        var scored: [(word: Int, cost: Double)] = []
        scored.reserveCapacity(topQuick.count)
        for (c, _) in topQuick {
            let word = Int(words[c])
            if word >= 0, neverSuggest.follows(word, after: previousWord) { continue }
            scored.append((word, spatial(c, aligned: true) + p.lmWeight * lmCost(word, after: previousWord)))
        }
        scored.sort { $0.cost < $1.cost }
        var candidates: [Candidate] = []
        for (word, cost) in scored.prefix(limit) {
            candidates.append(Candidate(text: word >= 0 ? model.word(word) : extraWords.texts[-1 - word], cost: cost))
        }
        return Reading(candidates: candidates, scored: words.count)
    }

    private func lmCost(_ id: Int, after previous: Int?) -> Double {
        func model(_ word: Int) -> Double {
            let backoff = 0.92 + self.model.unigramCost(word)
            guard let previous, let bigram = self.model.bigramCost(previous, word) else { return backoff }
            return min(bigram, backoff)
        }
        guard id < 0 else { return model(id) }
        var own = 0.92 + extraWords.costs[-1 - id]
        if let head = extraWords.heads[-1 - id], let previous {
            let alone = 0.92 + self.model.unigramCost(head)
            own += (self.model.bigramCost(previous, head) ?? alone + parameters.contractionMissingPair) - alone
        }
        return extraWords.modelIndex[-1 - id].map { min(own, model($0)) } ?? own
    }

    // MARK: - Geometry, in key pitches

    struct Vec: Equatable, Sendable {
        var x: Double
        var y: Double
    }

    private struct KeyGrid {
        static let skip: Int8 = -1
        static let missing: Int8 = -2
        var centres: [Vec] = []
        var distances: [Double] = []
        var keyOfCode: [Int8]
        var codesOfKey: [[UInt8]]

        init(_ keys: TypingDecoder.Keys, model: TypingDecoderModel, pitch: Vec) {
            var index: [Character: Int] = [:]
            for (character, point) in keys.centres.sorted(by: { $0.key < $1.key }) {
                index[character] = centres.count
                centres.append(Vec(x: Double(point.x) / pitch.x, y: Double(point.y) / pitch.y))
            }
            let count = centres.count
            distances = [Double](repeating: 0, count: count * count)
            for a in 0..<count {
                for b in (a + 1)..<count {
                    let d = SwipeDecoder.distance(centres[a], centres[b])
                    distances[a * count + b] = d
                    distances[b * count + a] = d
                }
            }
            keyOfCode = [Int8](repeating: Self.missing, count: model.characters.count)
            codesOfKey = [[UInt8]](repeating: [], count: count)
            for code in 1..<model.characters.count {
                if UInt8(code) == model.apostropheCode {
                    keyOfCode[code] = Self.skip
                    continue
                }
                let own = index[model.characters[code]]
                guard let key = own ?? index[model.characters[Int(model.baseCodes[code])]], key < 64 else { continue }
                keyOfCode[code] = Int8(key)
                codesOfKey[key].append(UInt8(code))
            }
        }
    }

    @inline(__always) static func distance(_ a: Vec, _ b: Vec) -> Double {
        ((a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y)).squareRoot()
    }

    @inline(__always) static func squared(_ a: Vec, _ b: Vec) -> Double {
        (a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y)
    }

    private static func nearest(_ centres: [Vec], to point: Vec, radius: Double, limit: Int) -> [(Int, Double)] {
        let sorted = centres.indices.map { ($0, squared(centres[$0], point)) }.sorted { $0.1 < $1.1 }
        var found = Array(sorted.prefix(limit).filter { $0.1 <= radius * radius })
        if found.count < 2 { found = Array(sorted.prefix(min(2, limit))) }
        return found
    }

    static func distance(from point: Vec, toPolyline line: [Vec]) -> Double {
        var best = Double.infinity
        for i in 1..<line.count {
            let a = line[i - 1], b = line[i]
            let dx = b.x - a.x, dy = b.y - a.y
            let span = dx * dx + dy * dy
            var t = span > 0 ? ((point.x - a.x) * dx + (point.y - a.y) * dy) / span : 0
            t = min(1, max(0, t))
            best = min(best, squared(point, Vec(x: a.x + t * dx, y: a.y + t * dy)))
        }
        return best.squareRoot()
    }

    @inline(__always)
    static func resamplePtr(
        _ line: UnsafePointer<Vec>,
        spans: UnsafePointer<Double>,
        count: Int,
        samples: Int,
        length: Double,
        out: UnsafeMutablePointer<Vec>
    ) {
        out[0] = line[0]
        out[samples - 1] = line[count - 1]
        guard samples > 2 else { return }
        let step = length / Double(samples - 1)
        var segment = 0
        var walked = 0.0
        var span = spans[0]
        for i in 1..<(samples - 1) {
            let target = step * Double(i)
            while walked + span < target, segment < count - 2 {
                walked += span
                segment += 1
                span = spans[segment]
            }
            let a = line[segment], b = line[segment + 1]
            let t = span > 0 ? min(1, max(0, (target - walked) / span)) : 0
            out[i] = Vec(x: a.x + t * (b.x - a.x), y: a.y + t * (b.y - a.y))
        }
    }

    static func normalized(_ points: [Vec]) -> [Vec] {
        points.withUnsafeBufferPointer { buf in
            let (centre, scale) = framePtr(buf.baseAddress!, count: buf.count)
            return points.map { Vec(x: ($0.x - centre.x) * scale, y: ($0.y - centre.y) * scale) }
        }
    }

    @inline(__always)
    private static func framePtr(_ buf: UnsafePointer<Vec>, count: Int) -> (Vec, Double) {
        var sx = 0.0, sy = 0.0
        var minX = Double.infinity, maxX = -Double.infinity, minY = Double.infinity, maxY = -Double.infinity
        for i in 0..<count {
            let v = buf[i]
            sx += v.x
            sy += v.y
            if v.x < minX { minX = v.x }
            if v.x > maxX { maxX = v.x }
            if v.y < minY { minY = v.y }
            if v.y > maxY { maxY = v.y }
        }
        let side = max(maxX - minX, maxY - minY)
        let n = Double(count)
        return (Vec(x: sx / n, y: sy / n), side > 1e-6 ? 1 / side : 1)
    }

    @inline(__always)
    private static func shapePtr(_ shape: UnsafePointer<Vec>, _ template: UnsafePointer<Vec>, count: Int) -> Double {
        let (centre, scale) = framePtr(template, count: count)
        var total = 0.0
        for i in 0..<count {
            let tx = (template[i].x - centre.x) * scale
            let ty = (template[i].y - centre.y) * scale
            let dx = shape[i].x - tx, dy = shape[i].y - ty
            total += dx * dx + dy * dy
        }
        return total / Double(count)
    }

    @inline(__always)
    private static func msdPtr(_ a: UnsafePointer<Vec>, _ b: UnsafePointer<Vec>, count: Int) -> Double {
        var total = 0.0
        for i in 0..<count {
            let dx = a[i].x - b[i].x, dy = a[i].y - b[i].y
            total += dx * dx + dy * dy
        }
        return total / Double(count)
    }

    @inline(__always)
    private static func warpedPtr(
        _ a: UnsafePointer<Vec>,
        _ b: UnsafePointer<Vec>,
        count n: Int,
        band: Int,
        r0: UnsafeMutablePointer<Double>,
        r1: UnsafeMutablePointer<Double>
    ) -> Double {
        for j in 0..<n { r0[j] = .infinity }
        var useZeroAsPrev = true
        for i in 0..<n {
            let prev = useZeroAsPrev ? r0 : r1
            let curr = useZeroAsPrev ? r1 : r0
            let lo = max(0, i - band), hi = min(n - 1, i + band)
            if lo > 0 { curr[lo - 1] = .infinity }
            if hi + 1 < n { curr[hi + 1] = .infinity }
            let ai = a[i]
            for j in lo...hi {
                let bj = b[j]
                let c = (ai.x - bj.x) * (ai.x - bj.x) + (ai.y - bj.y) * (ai.y - bj.y)
                var best = i == 0 && j == 0 ? 2 * c : Double.infinity
                if i > 0, j > 0 {
                    let diag = prev[j - 1] + 2 * c
                    if diag < best { best = diag }
                }
                if i > 0 {
                    let up = prev[j] + c
                    if up < best { best = up }
                }
                if j > lo {
                    let left = curr[j - 1] + c
                    if left < best { best = left }
                }
                curr[j] = best
            }
            useZeroAsPrev.toggle()
        }
        let finalRow = useZeroAsPrev ? r0 : r1
        return finalRow[n - 1] / Double(2 * n)
    }
}

extension KeyboardLayout {
    func joinedForSwipe(_ point: CGPoint) -> CGPoint {
        guard let split else { return point }
        if point.x <= split.leftEdge { return point }
        if point.x >= split.rightEdge { return CGPoint(x: point.x - split.shift, y: point.y) }
        let across = (point.x - split.leftEdge) / max(1, split.rightEdge - split.leftEdge)
        return CGPoint(x: split.leftEdge + across * SplitGeometry.gap, y: point.y)
    }

    /// The distance between neighbouring letter keys' centres across: uses `characterWidth` so
    /// 11-column layouts (German, Spanish, Norwegian, Swedish) and Dvorak match the drawn keys.
    var swipePitch: CGFloat { isSplit ? SplitGeometry.pitch : characterWidth + metrics.gap }
}
