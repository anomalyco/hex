import CoreGraphics
import Darwin
import Foundation

nonisolated extension SwipeDecoder {
    /// Empirical Bayes per-key 2D touch offset and anisotropic spread in key pitches.
    struct KeyGaussian: Equatable, Sendable {
        var muX: Double = 0
        var muY: Double = 0
        var sigmaX: Double = 0.29
        var sigmaY: Double = 0.26
        var rho: Double = 0

        @inline(__always)
        func mahalanobisSq(dx: Double, dy: Double, scale: Double = 1.0) -> Double {
            let sx = max(0.10, sigmaX * scale)
            let sy = max(0.10, sigmaY * scale)
            let r = max(-0.85, min(0.85, rho))
            let zX = dx / sx
            let zY = dy / sy
            return (zX * zX - 2.0 * r * zX * zY + zY * zY) / (1.0 - r * r)
        }
    }

    /// Read-only memory-mapped 608-byte Empirical Bayes per-key 2D Gaussian table ("HXKG" v1:
    /// 128-byte header + 40 x 12-byte Q12/Q14 records), costing zero dirty pages.
    final class KeyGaussians: @unchecked Sendable {
        static let expectedBytes = 608
        let byteCount: Int
        private let base: UnsafeRawPointer
        private let count: Int

        init?(url: URL) {
            let fd = open(url.path, O_RDONLY)
            guard fd >= 0 else { return nil }
            defer { close(fd) }
            var info = stat()
            guard fstat(fd, &info) == 0, info.st_size == Self.expectedBytes else { return nil }
            let size = Int(info.st_size)
            guard let mapped = mmap(nil, size, PROT_READ, MAP_PRIVATE, fd, 0), mapped != MAP_FAILED else { return nil }
            let base = UnsafeRawPointer(mapped)
            let magic = base.loadUnaligned(as: UInt32.self)
            let version = base.loadUnaligned(fromByteOffset: 4, as: UInt16.self)
            let count = Int(base.loadUnaligned(fromByteOffset: 6, as: UInt16.self))
            guard magic == 0x474B_5848, version == 1, count > 0, count <= 40, 128 + count * 12 <= size else {
                munmap(mapped, size)
                return nil
            }
            self.base = base
            self.byteCount = size
            self.count = count
        }

        deinit {
            munmap(UnsafeMutableRawPointer(mutating: base), byteCount)
        }

        @inline(__always)
        private func decodeRecord(at index: Int) -> (scalar: UInt16, gaussian: KeyGaussian) {
            let off = 128 + index * 12
            let scalar = base.loadUnaligned(fromByteOffset: off, as: UInt16.self)
            let mx = base.loadUnaligned(fromByteOffset: off + 2, as: Int16.self)
            let my = base.loadUnaligned(fromByteOffset: off + 4, as: Int16.self)
            let sx = base.loadUnaligned(fromByteOffset: off + 6, as: UInt16.self)
            let sy = base.loadUnaligned(fromByteOffset: off + 8, as: UInt16.self)
            let rho = base.loadUnaligned(fromByteOffset: off + 10, as: Int16.self)
            return (
                scalar,
                KeyGaussian(
                    muX: Double(mx) / 4096.0,
                    muY: Double(my) / 4096.0,
                    sigmaX: Double(sx) / 4096.0,
                    sigmaY: Double(sy) / 4096.0,
                    rho: Double(rho) / 16384.0
                )
            )
        }

        func entry(for character: Character) -> KeyGaussian? {
            guard character.unicodeScalars.count == 1,
                  let scalar = character.unicodeScalars.first,
                  scalar.value <= UInt32(UInt16.max) else { return nil }
            let target = UInt16(scalar.value)
            if target >= 97, target <= 122 {
                let idx = Int(target - 97)
                if idx < count {
                    let rec = decodeRecord(at: idx)
                    if rec.scalar == target { return rec.gaussian }
                }
            }
            for idx in 0..<count {
                let rec = decodeRecord(at: idx)
                if rec.scalar == target { return rec.gaussian }
            }
            return nil
        }

        private static let english: KeyGaussians? = loadBundled("en")

        static func bundled(_ language: String) -> KeyGaussians? {
            language == "en" ? english : nil
        }

        private static func loadBundled(_ language: String) -> KeyGaussians? {
            var url = Bundle.main.url(forResource: language, withExtension: "hxkg")
            if url == nil, let plugins = Bundle.main.builtInPlugInsURL,
               let keyboard = Bundle(url: plugins.appendingPathComponent("HEXKeyboard.appex")) {
                url = keyboard.url(forResource: language, withExtension: "hxkg")
            }
            return url.flatMap { KeyGaussians(url: $0) }
        }
    }

    static func isStandardQwerty(_ keys: TypingDecoder.Keys) -> Bool {
        guard let q = keys.centres["q"], let w = keys.centres["w"], let p = keys.centres["p"],
              let a = keys.centres["a"], let s = keys.centres["s"], let l = keys.centres["l"],
              let z = keys.centres["z"], let x = keys.centres["x"], let m = keys.centres["m"] else {
            return false
        }
        let py = keys.pitch.height
        return q.x < w.x && w.x < p.x && abs(q.y - p.y) <= py * 0.25
            && a.x < s.x && s.x < l.x && a.y > q.y + py * 0.5
            && z.x < x.x && x.x < m.x && z.y > a.y + py * 0.5
    }

    static func applyAnisotropicEndpointCosts(
        _ scored: inout [(word: Int, firstKey: Int, lastKey: Int, geo: Double, cost: Double)],
        rawCentres: [Vec],
        gaussians: [KeyGaussian?],
        start: Vec,
        end: Vec,
        weight: Double
    ) {
        guard weight > 0, scored.count >= 2, !gaussians.isEmpty else { return }
        for i in scored.indices {
            let fk = scored[i].firstKey
            let lk = scored[i].lastKey
            guard let fg = gaussians[fk], let lg = gaussians[lk] else { continue }
            let dfx = start.x - rawCentres[fk].x - fg.muX
            let dfy = start.y - rawCentres[fk].y - fg.muY
            let dlx = end.x - rawCentres[lk].x - lg.muX
            let dly = end.y - rawCentres[lk].y - lg.muY
            let mStart = min(12.0, fg.mahalanobisSq(dx: dfx, dy: dfy, scale: 1.35))
            let mEnd = min(12.0, lg.mahalanobisSq(dx: dlx, dy: dly, scale: 1.45))
            let isoStart = min(12.0, (dfx * dfx + dfy * dfy) / (0.38 * 0.38))
            let isoEnd = min(12.0, (dlx * dlx + dly * dly) / (0.42 * 0.42))
            scored[i].cost += 0.5 * weight * ((mStart - isoStart) + (mEnd - isoEnd))
        }
    }

    /// Per-gesture raw velocity and launch/lift kinematics extracted before 32-point arc-length
    /// resampling so uniform spatial resampling does not erase where the thumb sped up, slowed,
    /// touched down already in motion, or flicked off the final key.
    struct StrokeKinematics: Sendable {
        var medianSpeed = 0.0
        var medianDt = 0.0
        var startOrigin: Vec
        var startProjected: Vec
        var startBlend = 0.0
        var endOrigin: Vec
        var endForward: Vec
        var endBackward: Vec
        var endForwardBlend = 0.0
        var endBackwardBlend = 0.0
        var rawSpeedRatios: [Double] = []
        var rawTurns: [Double] = []
        var cumulativeArc: [Double] = []
    }

    /// Per-key kinematic summaries built once per swipe (<= 64 keys, stack/small-buffer sized).
    struct KeyKinematics: Sendable {
        /// Strength in 0...1 of a fast, straight pass-through across key k.
        var fastTransit: [Double]
        /// Lowest relative speed (v / v_median) observed within reach of key k along the interior.
        var minSpeedRatio: [Double]
    }

    static func computeStrokeKinematics(
        _ raw: [Vec],
        spans: [Double],
        arrivals: [Double],
        departures: [Double],
        totalLength: Double,
        timed: Bool,
        parameters p: Parameters
    ) -> StrokeKinematics {
        let first = raw[0]
        let last = raw[raw.count - 1]
        var kin = StrokeKinematics(
            startOrigin: first,
            startProjected: first,
            endOrigin: last,
            endForward: last,
            endBackward: last
        )
        var cumArc = [Double](repeating: 0, count: raw.count)
        for i in 1..<raw.count {
            cumArc[i] = cumArc[i - 1] + spans[i - 1]
        }
        kin.cumulativeArc = cumArc

        guard timed, raw.count >= 3, arrivals.count == raw.count, departures.count == raw.count else {
            return kin
        }

        var dts: [Double] = []
        dts.reserveCapacity(raw.count)
        for i in 1..<raw.count {
            let dt = arrivals[i] - departures[i - 1]
            if dt > 1e-4 { dts.append(dt) }
        }
        if !dts.isEmpty {
            dts.sort()
            kin.medianDt = dts[dts.count / 2]
        }

        var speeds = [Double](repeating: 0, count: raw.count)
        var turns = [Double](repeating: 0, count: raw.count)
        var validSpeeds: [Double] = []
        validSpeeds.reserveCapacity(raw.count)

        for i in 0..<raw.count {
            let lo = max(0, i - 1)
            let hi = min(raw.count - 1, i + 1)
            let ds = cumArc[hi] - cumArc[lo]
            let dt = max(departures[hi] - arrivals[lo], 1e-3)
            let v = ds / dt
            speeds[i] = v
            if i > 0, i < raw.count - 1, ds > 0.03 {
                validSpeeds.append(v)
                let ux = raw[i].x - raw[i - 1].x, uy = raw[i].y - raw[i - 1].y
                let wx = raw[i + 1].x - raw[i].x, wy = raw[i + 1].y - raw[i].y
                let lu = (ux * ux + uy * uy).squareRoot()
                let lw = (wx * wx + wy * wy).squareRoot()
                if lu > 1e-4, lw > 1e-4 {
                    let cosT = max(-1.0, min(1.0, (ux * wx + uy * wy) / (lu * lw)))
                    turns[i] = 1.0 - cosT
                }
            }
        }
        if validSpeeds.isEmpty {
            let totalDt = max((departures.last ?? 0) - (arrivals.first ?? 0), 1e-3)
            validSpeeds.append(totalLength / totalDt)
        }
        validSpeeds.sort()
        let medSpeed = max(validSpeeds[validSpeeds.count / 2], 1e-3)
        kin.medianSpeed = medSpeed
        kin.rawSpeedRatios = speeds.map { $0 / medSpeed }
        kin.rawTurns = turns

        // 1. Launch back-projection for moving late touch-downs.
        if totalLength >= 1.1 {
            var hi = 1
            while hi < raw.count - 1, cumArc[hi] < 0.25 { hi += 1 }
            let startArc = cumArc[hi]
            let startDt = max(departures[hi] - arrivals[0], 1e-3)
            let vStart = startArc / startDt
            let dx = raw[hi].x - first.x, dy = raw[hi].y - first.y
            let chord = (dx * dx + dy * dy).squareRoot()
            if chord > 0.08 {
                let gamma = min(1.0, max(0.0, (vStart / medSpeed - p.launchFrom) / (p.launchFull - p.launchFrom)))
                if gamma > 0 {
                    let step = gamma * min(p.projectionTime * vStart, p.startProjectionClamp)
                    kin.startProjected = Vec(x: first.x - step * (dx / chord), y: first.y - step * (dy / chord))
                    kin.startBlend = p.startProjectionWeight * gamma
                }
            }
        }

        // 2. Terminal velocity projection (early lift-off forward + ballistic overshoot back-track).
        if totalLength >= 0.9 {
            let endIdx = raw.count - 1
            var lo = endIdx - 1
            while lo > 0, (totalLength - cumArc[lo]) < 0.25 { lo -= 1 }
            let endArc = totalLength - cumArc[lo]
            let endDt = max(departures[endIdx] - arrivals[lo], 1e-3)
            let vEnd = endArc / endDt
            let dx = last.x - raw[lo].x, dy = last.y - raw[lo].y
            let chord = (dx * dx + dy * dy).squareRoot()
            if chord > 0.08 {
                let gamma = min(1.0, max(0.0, (vEnd / medSpeed - p.projectionFrom) / (p.projectionFull - p.projectionFrom)))
                if gamma > 0 {
                    let ux = dx / chord, uy = dy / chord
                    let fwdStep = gamma * min(p.projectionTime * vEnd, p.projectionClamp)
                    let backStep = gamma * min(p.projectionTime * vEnd, p.overshootClamp)
                    kin.endForward = Vec(x: last.x + fwdStep * ux, y: last.y + fwdStep * uy)
                    kin.endBackward = Vec(x: last.x - backStep * ux, y: last.y - backStep * uy)
                    kin.endForwardBlend = p.projectionWeight * gamma
                    kin.endBackwardBlend = p.overshootWeight * gamma
                }
            }
        }

        return kin
    }

    static func computeKeyKinematics(
        centres: [Vec],
        gesture: Gesture,
        parameters p: Parameters
    ) -> KeyKinematics {
        let keyCount = centres.count
        var transit = [Double](repeating: 0, count: keyCount)
        var minRatio = [Double](repeating: 1.0, count: keyCount)
        let kin = gesture.kinematics
        guard gesture.timed, !kin.rawSpeedRatios.isEmpty, gesture.raw.count >= 4 else {
            return KeyKinematics(fastTransit: transit, minSpeedRatio: minRatio)
        }

        let guardArc = min(p.evidenceGuard, gesture.length * 0.28)
        let transitReachSq = p.transitReach * p.transitReach
        let transitSpread = 2.0 * p.transitSigma * p.transitSigma
        let slowReachSq = 0.52 * 0.52

        centres.withUnsafeBufferPointer { cBuf in
            gesture.raw.withUnsafeBufferPointer { rBuf in
                kin.rawSpeedRatios.withUnsafeBufferPointer { srBuf in
                    kin.rawTurns.withUnsafeBufferPointer { tBuf in
                        kin.cumulativeArc.withUnsafeBufferPointer { arcBuf in
                            let cPtr = cBuf.baseAddress!
                            let rPtr = rBuf.baseAddress!
                            let srPtr = srBuf.baseAddress!
                            let tPtr = tBuf.baseAddress!
                            let arcPtr = arcBuf.baseAddress!
                            let nRaw = gesture.raw.count

                            for i in 1..<(nRaw - 1) {
                                let s = arcPtr[i]
                                guard s >= guardArc, s <= gesture.length - guardArc else { continue }
                                let pt = rPtr[i]
                                let ratio = srPtr[i]

                                if ratio < 0.95 {
                                    for k in 0..<keyCount {
                                        if squared(cPtr[k], pt) <= slowReachSq, ratio < minRatio[k] {
                                            minRatio[k] = ratio
                                        }
                                    }
                                }

                                let kappa = tPtr[i]
                                if ratio >= p.transitFrom, kappa < 0.075 {
                                    let nearSalient = gesture.evidence.contains { squared($0.point, pt) <= 0.55 * 0.55 }
                                        || gesture.repeats.contains { squared($0.point, pt) <= 0.60 * 0.60 }
                                    if !nearSalient {
                                        let speedTerm = min(1.0, (ratio - p.transitFrom) / max(0.1, p.transitFull - p.transitFrom))
                                        let straightTerm = 1.0 - kappa / 0.075
                                        let tau = speedTerm * straightTerm
                                        for k in 0..<keyCount {
                                            let d2 = squared(cPtr[k], pt)
                                            if d2 <= transitReachSq {
                                                let score = tau * exp(-d2 / transitSpread)
                                                if score > transit[k] { transit[k] = score }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        return KeyKinematics(fastTransit: transit, minSpeedRatio: minRatio)
    }

    static func polylineDistancesSq(from points: [Vec], toPolyline line: [Vec]) -> [Double] {
        var out = [Double](repeating: .infinity, count: points.count)
        guard line.count >= 2, !points.isEmpty else { return out }
        points.withUnsafeBufferPointer { pBuf in
            line.withUnsafeBufferPointer { lBuf in
                out.withUnsafeMutableBufferPointer { oBuf in
                    let pPtr = pBuf.baseAddress!
                    let lPtr = lBuf.baseAddress!
                    let oPtr = oBuf.baseAddress!
                    let pCount = pBuf.count
                    let lCount = lBuf.count
                    var i = 1
                    while i < lCount {
                        let ax = lPtr[i &- 1].x, ay = lPtr[i &- 1].y
                        let dx = lPtr[i].x - ax, dy = lPtr[i].y - ay
                        let span = dx * dx + dy * dy
                        let invSpan = span > 0 ? 1.0 / span : 0.0
                        var k = 0
                        while k < pCount {
                            let px = pPtr[k].x, py = pPtr[k].y
                            var t = ((px - ax) * dx + (py - ay) * dy) * invSpan
                            if t < 0 { t = 0 } else if t > 1 { t = 1 }
                            let qx = px - (ax + t * dx), qy = py - (ay + t * dy)
                            let d2 = qx * qx + qy * qy
                            if d2 < oPtr[k] { oPtr[k] = d2 }
                            k &+= 1
                        }
                        i &+= 1
                    }
                }
            }
        }
        return out
    }

    static func scoreEndpoints(
        centres: [Vec],
        start: Vec,
        end: Vec,
        kinematics kin: StrokeKinematics,
        parameters p: Parameters
    ) -> (starts: [(Int, Double)], startCost: [Double], endCost: [Double], endMask: UInt64) {
        let keyCount = centres.count
        var startCost = [Double](repeating: .infinity, count: keyCount)
        var startMask: UInt64 = 0
        for (k, _) in nearest(centres, to: start, radius: p.startRadius, limit: p.maxStartKeys) {
            startMask |= 1 &<< UInt64(k)
        }
        if kin.startBlend > 0 {
            for (k, _) in nearest(centres, to: kin.startProjected, radius: 1.35, limit: 3) {
                startMask |= 1 &<< UInt64(k)
            }
        }
        var startScored: [(Int, Double)] = []
        for k in 0..<keyCount where (startMask & (1 &<< UInt64(k))) != 0 {
            let c0 = p.cost(squared(centres[k], start), sigma: p.startSigma, stray: p.startStraySigma)
            let cProj = kin.startBlend > 0
                ? p.cost(squared(centres[k], kin.startProjected), sigma: p.startSigma, stray: p.startStraySigma)
                : c0
            startScored.append((k, mixedCost2(c0, cProj, weight: kin.startBlend)))
        }
        startScored.sort { $0.1 < $1.1 }
        let starts = Array(startScored.prefix(p.maxStartKeys))
        for (k, cost) in starts { startCost[k] = cost }

        var endCost = [Double](repeating: .infinity, count: keyCount)
        var endCandidateMask: UInt64 = 0
        for (k, _) in nearest(centres, to: end, radius: p.endRadius, limit: p.maxEndKeys) {
            endCandidateMask |= 1 &<< UInt64(k)
        }
        if kin.endForwardBlend + kin.endBackwardBlend > 0 {
            for (k, _) in nearest(centres, to: kin.endForward, radius: 1.35, limit: 4) {
                endCandidateMask |= 1 &<< UInt64(k)
            }
            for (k, _) in nearest(centres, to: kin.endBackward, radius: 1.35, limit: 4) {
                endCandidateMask |= 1 &<< UInt64(k)
            }
        }
        var endScored: [(Int, Double)] = []
        for k in 0..<keyCount where (endCandidateMask & (1 &<< UInt64(k))) != 0 {
            let c0 = p.cost(squared(centres[k], end), sigma: p.endSigma, stray: p.endStraySigma)
            let c1 = kin.endForwardBlend > 0
                ? p.cost(squared(centres[k], kin.endForward), sigma: p.endSigma, stray: p.endStraySigma)
                : c0
            let c2 = kin.endBackwardBlend > 0
                ? p.cost(squared(centres[k], kin.endBackward), sigma: p.endSigma, stray: p.endStraySigma)
                : c0
            endScored.append((k, mixedCost3(c0, c1, c2, w1: kin.endForwardBlend, w2: kin.endBackwardBlend)))
        }
        endScored.sort { $0.1 < $1.1 }
        let endCap = (kin.endForwardBlend + kin.endBackwardBlend > 0.05) ? min(64, p.maxEndKeys + 1) : p.maxEndKeys
        var endMask: UInt64 = 0
        for (k, cost) in endScored.prefix(endCap) {
            endCost[k] = cost
            endMask |= 1 &<< UInt64(k)
        }
        return (starts, startCost, endCost, endMask)
    }

    struct KeyGrid {
        static let skip: Int8 = -1
        static let missing: Int8 = -2
        var rawCentres: [Vec] = []
        var centres: [Vec] = []
        var gaussians: [KeyGaussian?] = []
        var distances: [Double] = []
        var keyOfCode: [Int8]
        var codesOfKey: [[UInt8]]

        init(
            _ keys: TypingDecoder.Keys,
            model: TypingDecoderModel,
            pitch: Vec,
            gaussians table: KeyGaussians?,
            centroidScale: Double
        ) {
            var index: [Character: Int] = [:]
            for (character, point) in keys.centres.sorted(by: { $0.key < $1.key }) {
                index[character] = centres.count
                let raw = Vec(x: Double(point.x) / pitch.x, y: Double(point.y) / pitch.y)
                rawCentres.append(raw)
                let g = table?.entry(for: character)
                gaussians.append(g)
                if let g, centroidScale != 0 {
                    centres.append(Vec(x: raw.x + g.muX * centroidScale, y: raw.y + g.muY * centroidScale))
                } else {
                    centres.append(raw)
                }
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

    static func closedReturnStartKey(
        centres: [Vec],
        rawCentres: [Vec],
        starts: [(Int, Double)],
        start: Vec,
        end: Vec,
        parameters p: Parameters
    ) -> Int {
        guard p.returnSymmetryBonus > 0, squared(start, end) <= 0.45 * 0.45,
              let bestStart = starts.first?.0 else { return -1 }
        let nearStart = min(squared(centres[bestStart], start), squared(rawCentres[bestStart], start))
        let nearEnd = min(squared(centres[bestStart], end), squared(rawCentres[bestStart], end))
        guard nearStart <= 0.45 * 0.45, nearEnd <= 0.45 * 0.45 else { return -1 }
        return bestStart
    }

    func lmCost(_ id: Int, after previous: Int?) -> Double {
        func modelCost(_ word: Int) -> Double {
            let backoff = 0.92 + model.unigramCost(word)
            guard let previous, let bigram = model.bigramCost(previous, word) else { return backoff }
            return min(bigram, backoff)
        }
        guard id < 0 else { return modelCost(id) }
        var own = 0.92 + extraWords.costs[-1 - id]
        if let head = extraWords.heads[-1 - id], let previous {
            let alone = 0.92 + model.unigramCost(head)
            own += (model.bigramCost(previous, head) ?? alone + parameters.contractionMissingPair) - alone
        }
        return extraWords.modelIndex[-1 - id].map { min(own, modelCost($0)) } ?? own
    }

    /// Numerically stable log-sum-exp endpoint mixture cost.
    @inline(__always)
    static func mixedCost2(_ c0: Double, _ c1: Double, weight w1: Double) -> Double {
        guard w1 > 1e-6 else { return c0 }
        let w0 = max(0.0, 1.0 - w1)
        let m = min(c0, c1)
        return m - log(w0 * exp(m - c0) + w1 * exp(m - c1))
    }

    @inline(__always)
    static func mixedCost3(_ c0: Double, _ c1: Double, _ c2: Double, w1: Double, w2: Double) -> Double {
        guard w1 + w2 > 1e-6 else { return c0 }
        let w0 = max(0.0, 1.0 - w1 - w2)
        let m = min(c0, min(c1, c2))
        return m - log(w0 * exp(m - c0) + w1 * exp(m - c1) + w2 * exp(m - c2))
    }

    /// Pulls acute interior template corners slightly inward along the unit angle bisector so
    /// rounded human thumb arcs are not penalized against keys inside the turn. Leaves
    /// out-and-back spikes (chord < cornerMinChord, such as "dad", "lol", "radar", "tot") untouched.
    @inline(__always)
    static func relaxCorners(
        _ raw: UnsafePointer<Vec>,
        count m: Int,
        parameters p: Parameters,
        outVertices: UnsafeMutablePointer<Vec>,
        outSpans: UnsafeMutablePointer<Double>
    ) -> Double {
        outVertices[0] = raw[0]
        if m == 2 {
            outVertices[1] = raw[1]
            let d = distance(raw[0], raw[1])
            outSpans[0] = d
            return d
        }
        let cosFrom = cos(p.cornerFrom * .pi / 180.0)
        let cosFull = cos(p.cornerFull * .pi / 180.0)
        let minChordSq = p.cornerMinChord * p.cornerMinChord
        var total = 0.0

        for idx in 1..<(m - 1) {
            let a = raw[idx - 1], b = raw[idx], c = raw[idx + 1]
            var pulled = b
            if p.cornerPull > 0, squared(a, c) >= minChordSq {
                let ux = b.x - a.x, uy = b.y - a.y
                let wx = c.x - b.x, wy = c.y - b.y
                let lu = (ux * ux + uy * uy).squareRoot()
                let lw = (wx * wx + wy * wy).squareRoot()
                if lu > 1e-4, lw > 1e-4 {
                    let cosTurn = (ux * wx + uy * wy) / (lu * lw)
                    if cosTurn < cosFrom {
                        let ramp = min(1.0, max(0.0, (cosFrom - cosTurn) / max(1e-4, cosFrom - cosFull)))
                        let dx = wx / lw - ux / lu
                        let dy = wy / lw - uy / lu
                        let dirLen = (dx * dx + dy * dy).squareRoot()
                        if dirLen > 1e-4 {
                            let step = min(p.cornerPull, 0.20 * min(lu, lw)) * ramp
                            pulled = Vec(x: b.x + step * (dx / dirLen), y: b.y + step * (dy / dirLen))
                        }
                    }
                }
            }
            outVertices[idx] = pulled
            let seg = distance(outVertices[idx - 1], pulled)
            outSpans[idx - 1] = seg
            total += seg
        }
        outVertices[m - 1] = raw[m - 1]
        let lastSeg = distance(outVertices[m - 2], raw[m - 1])
        outSpans[m - 2] = lastSeg
        total += lastSeg
        return total
    }

    private static let sentenceStartContractions: Set<String> = [
        "i'm", "don't", "can't", "won't", "didn't", "doesn't", "isn't",
        "i'll", "i've", "that's", "there's", "what's", "you're", "they're", "let's",
    ]

    /// Applies two-sided bigram log-likelihood reranking within tight geometric ties and a
    /// sentence-start boost for unambiguous contractions.
    static func rerankWithContext(
        _ scored: inout [(word: Int, firstKey: Int, lastKey: Int, geo: Double, cost: Double)],
        model: TypingDecoderModel,
        extraWords: ExtraWords,
        previousWord: Int?,
        startsSentence: Bool,
        parameters p: Parameters
    ) {
        guard !scored.isEmpty else { return }

        if startsSentence, previousWord == nil, p.sentenceStartContractionBonus > 0 {
            for i in scored.indices where scored[i].word < 0 {
                let extraIdx = -1 - scored[i].word
                let lower = extraWords.texts[extraIdx].lowercased()
                if sentenceStartContractions.contains(lower) {
                    scored[i].cost -= p.sentenceStartContractionBonus
                }
            }
            return
        }

        guard let prev = previousWord, scored.count >= 2, p.contextWeight > 0 else { return }
        var bestGeo = Double.infinity
        var bestCost = Double.infinity
        for item in scored {
            if item.geo < bestGeo { bestGeo = item.geo }
            if item.cost < bestCost { bestCost = item.cost }
        }

        let prevUnigram = model.unigramCost(prev)
        let prevFreqStrength = min(1.0, max(0.0, (9.0 - prevUnigram) / 4.5))
        let missingPenalty = p.contextMissingPair * prevFreqStrength
        let extraWeight = max(0.0, p.contextWeight - p.contextLmWeight)

        for i in scored.indices {
            guard scored[i].geo - bestGeo <= p.contextGeoWindow,
                  scored[i].cost - bestCost <= 3.5 else { continue }
            let w = scored[i].word
            if w >= 0 {
                let backoff = 0.92 + model.unigramCost(w)
                if let bg = model.bigramCost(prev, w) {
                    if bg < backoff {
                        scored[i].cost += extraWeight * max(-5.0, bg - backoff)
                    } else {
                        scored[i].cost += min(2.0, bg - backoff)
                    }
                } else if scored[i].geo > bestGeo + 0.15 {
                    scored[i].cost += missingPenalty
                }
            } else {
                let idx = -1 - w
                if let head = extraWords.heads[idx], let bg = model.bigramCost(prev, head) {
                    let headBackoff = 0.92 + model.unigramCost(head)
                    if bg < headBackoff {
                        scored[i].cost += extraWeight * max(-5.0, bg - headBackoff)
                    }
                }
            }
        }
    }
}
