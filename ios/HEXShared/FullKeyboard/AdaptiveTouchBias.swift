import CoreGraphics
import Foundation

/// Exponentially weighted sufficient statistics for one thumb zone (left or right half of a
/// keyboard plane), measured in key pitches from each key's stock drawn centre.
nonisolated struct AdaptiveTouchZoneStats: Equatable, Sendable {
    var weight: Float = 0
    var meanX: Float = 0
    var meanY: Float = 0

    mutating func add(x: Float, y: Float, weight w: Float) {
        guard w > 0 else { return }
        weight = min(AdaptiveTouchModel.maxWeight, weight + w)
        let eta = min(1, max(w / weight, AdaptiveTouchModel.zoneAlpha * w))
        meanX += eta * (x - meanX)
        meanY += eta * (y - meanY)
    }
}

/// Exponentially weighted sufficient statistics and promoted centre offset for one physical
/// letter slot, in key pitches from the drawn keycap centre.
nonisolated struct AdaptiveTouchSlotStats: Equatable, Sendable {
    var weight: Float = 0
    var meanX: Float = 0
    var meanY: Float = 0
    var variance: Float = 0
    var snapX: Float = 0
    var snapY: Float = 0

    mutating func add(x: Float, y: Float, weight w: Float) {
        guard w > 0 else { return }
        weight = min(AdaptiveTouchModel.maxWeight, weight + w)
        let eta = min(1, max(w / weight, AdaptiveTouchModel.slotAlpha * w))
        let dx = x - meanX
        let dy = y - meanY
        meanX += eta * dx
        meanY += eta * dy
        variance = max(0, (1 - eta) * (variance + eta * (dx * dx + dy * dy)))
    }
}

/// Adaptive touch v2 hierarchical Empirical Bayes + recency EMA bias store.
///
/// Hierarchy per geometry context:
///   0 -> Global -> HandZone (Left / Right) -> Physical Key Slot
///
/// Serializes to a fixed 1,728-byte binary record containing zero characters, words, key
/// sequences, or timestamps; slots with fewer than 8 weighted taps serialize their raw moments
/// as zero (k-anonymity).
///
/// What a promoted snapshot always holds, for every key, in key pitches (`promote`,
/// `separate`; the proofs are in `docs/keyboard.md`, Adaptive touch):
/// - its centre stays inside its own key's cell: at most `boundX` across and `boundY` down
///   or up, both under half a pitch, so no centre ever reaches a neighbour's keycap centre
///   and no two centres ever trade places on either axis;
/// - keys side by side keep at least 0.75 of their stock gap, and keys on rows above one
///   another at least 0.70 of a row.
nonisolated struct AdaptiveTouchModel: Equatable, Sendable {
    static let contextLimit = 4
    static let slotLimit = 40
    /// A candidate snapshot forms at this many admitted taps and updates every `promotionEvery`.
    static let candidateTaps = 25
    static let promotionEvery = 25
    /// Personal centres engage once a context has `activeTaps` across `activeSessions` sessions
    /// and beats stock centres on the recent log-likelihood monitor.
    static let activeTaps = 150
    static let activeSessions = 2
    /// How far a learned centre may sit from its keycap's, per axis: under half a pitch, so
    /// it never leaves its own key's cell, and wide enough for a thumb that lands a third of
    /// a key low or high (0.22 and 0.24 clipped those).
    static let boundX: Float = 0.32
    static let boundY: Float = 0.40
    /// The most a gap between neighbours may shrink: keys side by side (`adjacentPairs`) and
    /// keys on rows above one another (`stackedPairs`).
    static let minNeighborDeltaX: Float = -0.25
    static let minStackedDeltaY: Float = -0.30
    static let step: Float = 0.04
    /// Snapshot offsets are whole 1/256ths of a pitch, in memory as on disk, so what the
    /// decoder reads is exactly what was checked and saved.
    static let snapScale: Float = 256
    /// Saturating effective sample weight and per-tap EMA floors (~4% per 5-tap word on zones).
    static let maxWeight: Float = 375
    static let zoneAlpha: Float = 0.00813
    static let slotAlpha: Float = 0.02
    /// Empirical Bayes shrinkage pseudocounts (in weak-tap equivalents).
    static let globalPrior: Float = 25
    static let zonePrior: Float = 15
    static let keyPrior: Float = 40
    /// Minimum per-slot weight persisted to disk (k-anonymity), minimum meaningful bias above
    /// zero-mean sampling noise (the larger of a thumb zone's shift and the keys' own
    /// tap-weighted RMS offset, so a thumb that lands low on one row and high on another
    /// counts though its zone averages out), and unimodal variance ceiling over Huber-gated
    /// support.
    static let minSerializedSlotWeight: Float = 8
    static let minEffectiveZoneShift: Float = 0.08
    static let maxUnimodalVariance: Float = 0.20

    struct Context: Equatable, Sendable {
        /// `AdaptiveTouchGeometry.key`; 0 for an unused context slot.
        var geometry: UInt64 = 0
        var regime: UInt8 = 0
        var hasSnapshot = false
        var inUse = false
        var learning = false
        var bimodal = false
        var sessions: UInt16 = 0
        var lastUsed: UInt32 = 0
        var accepted: UInt32 = 0
        var sessionStamp: UInt32 = 0
        var sincePromotion: UInt32 = 0
        var promotions: UInt32 = 0
        var weak: UInt32 = 0
        var picked: UInt32 = 0
        var strong: UInt32 = 0
        var zoneLeft = AdaptiveTouchZoneStats()
        var zoneRight = AdaptiveTouchZoneStats()

        var isActiveEligible: Bool {
            hasSnapshot && !bimodal
                && accepted >= UInt32(AdaptiveTouchModel.activeTaps)
                && sessions >= UInt16(AdaptiveTouchModel.activeSessions)
        }
    }

    /// Reset generation (`AdaptiveTouchSettings.resetAt`).
    var generation: TimeInterval = 0
    var clock: UInt32 = 0
    var session: UInt32 = 0
    var contexts = [Context](repeating: Context(), count: contextLimit)
    var slots = [AdaptiveTouchSlotStats](repeating: AdaptiveTouchSlotStats(), count: contextLimit * slotLimit)

    init() {}

    @inline(__always) static func slotIndex(_ context: Int, _ slot: Int) -> Int {
        context * slotLimit + slot
    }

    func offset(context: Int, slot: Int) -> (x: Float, y: Float) {
        let s = slots[Self.slotIndex(context, slot)]
        return (s.snapX, s.snapY)
    }

    func slotStats(context: Int, slot: Int) -> AdaptiveTouchSlotStats {
        slots[Self.slotIndex(context, slot)]
    }

    func context(geometry: UInt64, regime: UInt8) -> Int? {
        contexts.firstIndex { $0.geometry == geometry && $0.regime == regime }
    }

    /// Finds or allocates a context slot for `(geometry, regime)`, evicting LRU when full.
    mutating func ensureContext(geometry: UInt64, regime: UInt8) -> Int {
        clock &+= 1
        if let found = context(geometry: geometry, regime: regime) {
            contexts[found].lastUsed = clock
            return found
        }
        let free = contexts.firstIndex { $0.geometry == 0 }
            ?? contexts.indices.min { contexts[$0].lastUsed < contexts[$1].lastUsed }!
        clear(free)
        contexts[free].geometry = geometry
        contexts[free].regime = regime
        contexts[free].lastUsed = clock
        return free
    }

    mutating func clear(_ c: Int) {
        contexts[c] = Context()
        let base = Self.slotIndex(c, 0)
        for i in base..<(base + Self.slotLimit) {
            slots[i] = AdaptiveTouchSlotStats()
        }
    }

    /// Updates zone and per-slot sufficient statistics with a pitch-normalized residual `(x, y)`.
    mutating func add(context c: Int, slot: Int, isRight: Bool, x: Float, y: Float, weight w: Float) {
        guard w > 0, slot >= 0, slot < Self.slotLimit else { return }
        if isRight {
            contexts[c].zoneRight.add(x: x, y: y, weight: w)
        } else {
            contexts[c].zoneLeft.add(x: x, y: y, weight: w)
        }
        slots[Self.slotIndex(c, slot)].add(x: x, y: y, weight: w)
        contexts[c].accepted = min(UInt32(UInt16.max), contexts[c].accepted &+ 1)
        contexts[c].sincePromotion &+= 1
    }

    /// Computes 3-stage Empirical Bayes posterior offsets (Global -> HandZone -> Key), checks
    /// unimodal spread, steps at most `step` pitch, clamps to `[-boundX, boundX] x [-boundY, boundY]`,
    /// rounds toward the keycap to 1/256 pitch and keeps neighbours apart (`separate`).
    mutating func promote(context c: Int, geometry: AdaptiveTouchGeometry) {
        let count = min(geometry.letters.count, Self.slotLimit)
        let base = Self.slotIndex(c, 0)

        var varWeightedSum: Float = 0
        var varWeightTotal: Float = 0
        for s in 0..<count {
            let st = slots[base + s]
            if st.weight >= 4 {
                varWeightedSum += st.weight * st.variance
                varWeightTotal += st.weight
            }
        }
        if varWeightTotal >= 16, (varWeightedSum / varWeightTotal) > Self.maxUnimodalVariance {
            contexts[c].bimodal = true
            contexts[c].inUse = false
            contexts[c].sincePromotion = 0
            return
        }
        contexts[c].bimodal = false

        let zl = contexts[c].zoneLeft
        let zr = contexts[c].zoneRight
        let totalW = zl.weight + zr.weight
        let sumGlobalX = zl.weight * zl.meanX + zr.weight * zr.meanX
        let sumGlobalY = zl.weight * zl.meanY + zr.weight * zr.meanY
        let globalX = sumGlobalX / (totalW + Self.globalPrior)
        let globalY = sumGlobalY / (totalW + Self.globalPrior)

        let leftX = (zl.weight * zl.meanX + Self.zonePrior * globalX) / (zl.weight + Self.zonePrior)
        let leftY = (zl.weight * zl.meanY + Self.zonePrior * globalY) / (zl.weight + Self.zonePrior)
        let rightX = (zr.weight * zr.meanX + Self.zonePrior * globalX) / (zr.weight + Self.zonePrior)
        let rightY = (zr.weight * zr.meanY + Self.zonePrior * globalY) / (zr.weight + Self.zonePrior)

        var muX = [Float](repeating: 0, count: count)
        var muY = [Float](repeating: 0, count: count)
        var spreadSum: Float = 0
        var spreadWeight: Float = 0
        for s in 0..<count {
            let isRight = geometry.isRightZone[s]
            let hx = isRight ? rightX : leftX
            let hy = isRight ? rightY : leftY
            let st = slots[base + s]
            muX[s] = (st.weight * st.meanX + Self.keyPrior * hx) / (st.weight + Self.keyPrior)
            muY[s] = (st.weight * st.meanY + Self.keyPrior * hy) / (st.weight + Self.keyPrior)
            spreadSum += st.weight * (muX[s] * muX[s] + muY[s] * muY[s])
            spreadWeight += st.weight
        }
        let keysMag = spreadWeight > 0 ? (spreadSum / spreadWeight).squareRoot() : 0

        let leftMag = (leftX * leftX + leftY * leftY).squareRoot()
        let rightMag = (rightX * rightX + rightY * rightY).squareRoot()
        if max(leftMag, rightMag, keysMag) < Self.minEffectiveZoneShift {
            for s in 0..<count {
                slots[base + s].snapX = 0
                slots[base + s].snapY = 0
            }
            contexts[c].hasSnapshot = false
            contexts[c].inUse = false
            contexts[c].sincePromotion = 0
            return
        }

        var nextX = [Int](repeating: 0, count: count)
        var nextY = [Int](repeating: 0, count: count)
        for s in 0..<count {
            let st = slots[base + s]
            nextX[s] = Self.quantized(Self.clamp(muX[s], st.snapX - Self.step, st.snapX + Self.step), bound: Self.boundX)
            nextY[s] = Self.quantized(Self.clamp(muY[s], st.snapY - Self.step, st.snapY + Self.step), bound: Self.boundY)
        }
        Self.separate(x: &nextX, y: &nextY, geometry: geometry)
        for s in 0..<count {
            slots[base + s].snapX = Float(nextX[s]) / Self.snapScale
            slots[base + s].snapY = Float(nextY[s]) / Self.snapScale
        }
        contexts[c].hasSnapshot = true
        contexts[c].sincePromotion = 0
        contexts[c].promotions &+= 1
    }

    @inline(__always) private static func clamp(_ v: Float, _ lo: Float, _ hi: Float) -> Float {
        min(hi, max(lo, v))
    }

    /// `offset` (key pitches) inside `bound`, as whole 1/256ths rounded toward the keycap.
    static func quantized(_ offset: Float, bound: Float) -> Int {
        Int((clamp(offset, -bound, bound) * snapScale).rounded(.towardZero))
    }

    /// Moves a snapshot's offsets (whole 1/256ths of a pitch, inside the bounds) as little
    /// as it takes for every pair of neighbours to keep its distance: along a row no right
    /// key's offset more than 0.25 pitch left of its left neighbour's, and down the rows no
    /// lower key's more than 0.30 pitch above the key over it. Offsets that already do are
    /// returned as they are, none leaves the bounds, and a key moves at most half the
    /// worst squeeze it is part of.
    static func separate(x: inout [Int], y: inout [Int], geometry: AdaptiveTouchGeometry) {
        let count = min(x.count, y.count, geometry.letters.count)
        keepApart(
            &x, count: count, rank: geometry.columns, slack: Int((-minNeighborDeltaX * snapScale).rounded(.down)),
            pairs: geometry.adjacentPairs.map { ($0.left, $0.right) }
        )
        keepApart(
            &y, count: count, rank: geometry.rows, slack: Int((-minStackedDeltaY * snapScale).rounded(.down)),
            pairs: geometry.stackedPairs.map { ($0.upper, $0.lower) }
        )
    }

    /// One axis of `separate`. A pair `(a, b)` asks `values[b] - values[a] >= -slack`, and
    /// `rank` rises by exactly one from `a` to `b`, so with `z = value + rank * slack` it asks
    /// only that `z` never falls from `a` to `b`. Each key then takes the midpoint (rounded
    /// down) of the highest `z` among the keys that lead to it, itself included, and the
    /// lowest among the keys it leads to: both rise along every pair, so the midpoint does.
    private static func keepApart(_ values: inout [Int], count: Int, rank: [Int], slack: Int, pairs: [(Int, Int)]) {
        guard count > 0, rank.count >= count, slack >= 0 else { return }
        var before = [[Int]](repeating: [], count: count)
        var after = [[Int]](repeating: [], count: count)
        for (a, b) in pairs where a < count && b < count && rank[b] == rank[a] + 1 {
            before[b].append(a)
            after[a].append(b)
        }
        let z = (0..<count).map { values[$0] + rank[$0] * slack }
        let order = (0..<count).sorted { rank[$0] == rank[$1] ? $0 < $1 : rank[$0] < rank[$1] }
        var highest = z
        var lowest = z
        for i in order {
            for a in before[i] { highest[i] = max(highest[i], highest[a]) }
        }
        for i in order.reversed() {
            for b in after[i] { lowest[i] = min(lowest[i], lowest[b]) }
        }
        for i in 0..<count {
            values[i] = ((highest[i] + lowest[i]) >> 1) - rank[i] * slack
        }
    }

    // MARK: - Fixed 1,728-Byte Binary Schema (v3; v2 differs only in its snapshots' scale)

    static let magic: UInt32 = 0x5441_5848 // "HXAT"
    static let version: UInt16 = 3
    /// Version 2 kept snapshots in 1/512ths of a pitch, inside its own tighter bounds
    /// (0.22 across, 0.24 down); they are read at half scale, rounded toward the keycap.
    private static let legacyVersion: UInt16 = 2
    private static let legacySnapMaxX = 112
    private static let legacySnapMaxY = 122
    static let headerBytes = 32
    static let contextBytes = 24
    static let slotBytes = 10
    static let byteCount = headerBytes + contextLimit * contextBytes + contextLimit * slotLimit * slotBytes // 1,728 B

    static let snapMaxX: Int = Int((boundX * snapScale).rounded(.towardZero)) // 81
    static let snapMaxY: Int = Int((boundY * snapScale).rounded(.towardZero)) // 102

    func serialized() -> Data {
        var bytes = [UInt8](repeating: 0, count: Self.byteCount)
        func putU8(_ at: Int, _ v: UInt8) { bytes[at] = v }
        func putI8(_ at: Int, _ v: Int8) { bytes[at] = UInt8(bitPattern: v) }
        func putU16(_ at: Int, _ v: UInt16) {
            let le = v.littleEndian
            bytes[at] = UInt8(truncatingIfNeeded: le)
            bytes[at + 1] = UInt8(truncatingIfNeeded: le >> 8)
        }
        func putI16(_ at: Int, _ v: Int16) { putU16(at, UInt16(bitPattern: v)) }
        func putU32(_ at: Int, _ v: UInt32) {
            let le = v.littleEndian
            for k in 0..<4 { bytes[at + k] = UInt8(truncatingIfNeeded: le >> (8 * k)) }
        }
        func putU64(_ at: Int, _ v: UInt64) {
            let le = v.littleEndian
            for k in 0..<8 { bytes[at + k] = UInt8(truncatingIfNeeded: le >> (8 * k)) }
        }
        func quantizeW(_ w: Float) -> UInt16 {
            UInt16(clamping: Int((Self.clamp(w, 0, Self.maxWeight) * 16).rounded()))
        }
        func quantizeMean(_ m: Float) -> Int16 {
            Int16(clamping: Int((Self.clamp(m, -2, 2) * 1024).rounded()))
        }
        func quantizeVar(_ v: Float) -> UInt16 {
            UInt16(clamping: Int((Self.clamp(v, 0, 4) * 1024).rounded()))
        }
        func quantizeSnap(_ s: Float, maxAbs: Float) -> Int8 {
            Int8(clamping: Self.quantized(s, bound: maxAbs))
        }

        // Header (32 B)
        putU32(0, Self.magic)
        putU16(4, Self.version)
        putU16(6, UInt16(Self.headerBytes))
        putU64(8, generation.bitPattern)
        putU16(16, UInt16(Self.contextLimit))
        putU16(18, UInt16(Self.slotLimit))
        putU16(20, UInt16(truncatingIfNeeded: clock))
        putU16(22, UInt16(truncatingIfNeeded: session))
        putU32(28, 0)

        // Rank contexts by lastUsed so LRU order survives reload inside 2 flag bits.
        let order = contexts.indices.sorted { contexts[$0].lastUsed < contexts[$1].lastUsed }
        var rankOf = [UInt8](repeating: 0, count: Self.contextLimit)
        for (rank, idx) in order.enumerated() { rankOf[idx] = UInt8(rank & 0x3) }

        // 4 Context Headers (4 * 24 B = 96 B)
        for cIdx in 0..<Self.contextLimit {
            let c = contexts[cIdx]
            guard c.geometry != 0 else { continue }
            let at = Self.headerBytes + cIdx * Self.contextBytes
            putU64(at, c.geometry)
            putU16(at + 8, quantizeW(c.zoneLeft.weight))
            putI16(at + 10, quantizeMean(c.zoneLeft.meanX))
            putI16(at + 12, quantizeMean(c.zoneLeft.meanY))
            putU16(at + 14, quantizeW(c.zoneRight.weight))
            putI16(at + 16, quantizeMean(c.zoneRight.meanX))
            putI16(at + 18, quantizeMean(c.zoneRight.meanY))
            putU8(at + 20, UInt8(min(255, c.sessions)))
            let flags: UInt8 = (c.hasSnapshot ? 1 : 0)
                | (c.inUse ? 2 : 0)
                | (c.learning ? 4 : 0)
                | ((c.regime & 1) << 3)
                | (c.bimodal ? 16 : 0)
                | (rankOf[cIdx] << 5)
            putU8(at + 21, flags)
            putU16(at + 22, UInt16(min(UInt32(UInt16.max), c.accepted)))
        }

        // 4 * 40 Slot Records (160 * 10 B = 1,600 B)
        let slotsOffset = Self.headerBytes + Self.contextLimit * Self.contextBytes
        for cIdx in 0..<Self.contextLimit where contexts[cIdx].geometry != 0 {
            let hasSnap = contexts[cIdx].hasSnapshot
            for sIdx in 0..<Self.slotLimit {
                let st = slots[Self.slotIndex(cIdx, sIdx)]
                let at = slotsOffset + (cIdx * Self.slotLimit + sIdx) * Self.slotBytes
                if st.weight >= Self.minSerializedSlotWeight {
                    putU16(at, quantizeW(st.weight))
                    putI16(at + 2, quantizeMean(st.meanX))
                    putI16(at + 4, quantizeMean(st.meanY))
                    putU16(at + 8, quantizeVar(st.variance))
                }
                if hasSnap {
                    putI8(at + 6, quantizeSnap(st.snapX, maxAbs: Self.boundX))
                    putI8(at + 7, quantizeSnap(st.snapY, maxAbs: Self.boundY))
                }
            }
        }

        let sum = bytes.withUnsafeBufferPointer { buf in
            Self.checksum(UnsafeRawBufferPointer(buf))
        }
        putU32(24, sum)
        return Data(bytes)
    }

    /// Zero-copy parse from a 1,728-byte mapped buffer; nil on version, size, checksum, or bound error.
    init?(data: Data) {
        guard data.count == Self.byteCount else { return nil }
        let parsed: AdaptiveTouchModel? = data.withUnsafeBytes { raw in
            guard raw.count == Self.byteCount else { return nil }
            func u8(_ at: Int) -> UInt8 { raw.load(fromByteOffset: at, as: UInt8.self) }
            func i8(_ at: Int) -> Int8 { Int8(bitPattern: u8(at)) }
            func u16(_ at: Int) -> UInt16 {
                UInt16(u8(at)) | (UInt16(u8(at + 1)) << 8)
            }
            func i16(_ at: Int) -> Int16 { Int16(bitPattern: u16(at)) }
            func u32(_ at: Int) -> UInt32 {
                UInt32(u16(at)) | (UInt32(u16(at + 2)) << 16)
            }
            func u64(_ at: Int) -> UInt64 {
                UInt64(u32(at)) | (UInt64(u32(at + 4)) << 32)
            }

            let fileVersion = u16(4)
            let isLegacy = fileVersion == Self.legacyVersion
            guard u32(0) == Self.magic,
                  fileVersion == Self.version || isLegacy,
                  Int(u16(6)) == Self.headerBytes,
                  Int(u16(16)) == Self.contextLimit,
                  Int(u16(18)) == Self.slotLimit,
                  u32(28) == 0,
                  u32(24) == Self.checksum(raw) else { return nil }

            var m = AdaptiveTouchModel()
            m.generation = TimeInterval(bitPattern: u64(8))
            guard m.generation.isFinite, m.generation >= 0 else { return nil }
            let rawClock = UInt32(u16(20))
            m.session = UInt32(u16(22))

            var maxRank: UInt32 = 0
            for cIdx in 0..<Self.contextLimit {
                let at = Self.headerBytes + cIdx * Self.contextBytes
                let geo = u64(at)
                guard geo != 0 else { continue }
                var c = Context()
                c.geometry = geo
                let lw = Float(u16(at + 8)) / 16
                let lx = Float(i16(at + 10)) / 1024
                let ly = Float(i16(at + 12)) / 1024
                let rw = Float(u16(at + 14)) / 16
                let rx = Float(i16(at + 16)) / 1024
                let ry = Float(i16(at + 18)) / 1024
                guard lw <= Self.maxWeight, rw <= Self.maxWeight,
                      abs(lx) <= 2, abs(ly) <= 2, abs(rx) <= 2, abs(ry) <= 2 else { return nil }
                c.zoneLeft = AdaptiveTouchZoneStats(weight: lw, meanX: lx, meanY: ly)
                c.zoneRight = AdaptiveTouchZoneStats(weight: rw, meanX: rx, meanY: ry)
                c.sessions = UInt16(u8(at + 20))
                let flags = u8(at + 21)
                c.hasSnapshot = (flags & 1) != 0
                c.inUse = (flags & 2) != 0
                c.learning = (flags & 4) != 0
                c.regime = (flags >> 3) & 1
                c.bimodal = (flags & 16) != 0
                let rank = UInt32((flags >> 5) & 0x3) + 1
                c.lastUsed = rank
                maxRank = max(maxRank, rank)
                c.accepted = UInt32(u16(at + 22))
                c.sessionStamp = m.session
                m.contexts[cIdx] = c
            }
            m.clock = max(rawClock, maxRank)

            let slotsOffset = Self.headerBytes + Self.contextLimit * Self.contextBytes
            for cIdx in 0..<Self.contextLimit where m.contexts[cIdx].geometry != 0 {
                for sIdx in 0..<Self.slotLimit {
                    let at = slotsOffset + (cIdx * Self.slotLimit + sIdx) * Self.slotBytes
                    let w = Float(u16(at)) / 16
                    let mx = Float(i16(at + 2)) / 1024
                    let my = Float(i16(at + 4)) / 1024
                    var sx = Int(i8(at + 6))
                    var sy = Int(i8(at + 7))
                    let v = Float(u16(at + 8)) / 1024
                    guard w <= Self.maxWeight, abs(mx) <= 2, abs(my) <= 2, v <= 4,
                          abs(sx) <= (isLegacy ? Self.legacySnapMaxX : Self.snapMaxX),
                          abs(sy) <= (isLegacy ? Self.legacySnapMaxY : Self.snapMaxY) else { return nil }
                    if isLegacy {
                        sx /= 2
                        sy /= 2
                    }
                    m.slots[Self.slotIndex(cIdx, sIdx)] = AdaptiveTouchSlotStats(
                        weight: w,
                        meanX: mx,
                        meanY: my,
                        variance: v,
                        snapX: Float(sx) / Self.snapScale,
                        snapY: Float(sy) / Self.snapScale
                    )
                }
            }
            return m
        }
        guard let parsed else { return nil }
        self = parsed
    }

    /// FNV-1a 32 over header bytes `0..<24` and payload bytes `32..<1728`.
    private static func checksum(_ raw: UnsafeRawBufferPointer) -> UInt32 {
        var h: UInt32 = 0x811C_9DC5
        for i in 0..<24 {
            h = (h ^ UInt32(raw.load(fromByteOffset: i, as: UInt8.self))) &* 0x0100_0193
        }
        for i in 32..<byteCount {
            h = (h ^ UInt32(raw.load(fromByteOffset: i, as: UInt8.self))) &* 0x0100_0193
        }
        return h
    }
}
