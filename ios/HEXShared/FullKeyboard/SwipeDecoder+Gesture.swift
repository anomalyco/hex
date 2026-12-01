import CoreGraphics
import Foundation

nonisolated extension SwipeDecoder {
    /// A local micro-loop or deliberate key-hold signaling a repeated letter ("too", "off", "poll").
    struct RepeatSite: Equatable, Sendable {
        var point: Vec
        var strength: Double
    }

    struct Gesture {
        var raw: [Vec] = []
        var length = 0.0
        var points: [Vec]
        var shape: [Vec]
        var evidence: [Evidence] = []
        var repeats: [RepeatSite] = []
        var timed = false

        init?(_ path: [CGPoint], times: [TimeInterval]?, pitch: Vec, parameters p: Parameters) {
            let validTimes = times?.count == path.count ? times : nil
            var fullRaw: [Vec] = []
            var arrivals: [Double] = []
            var departures: [Double] = []
            fullRaw.reserveCapacity(path.count)
            if validTimes != nil {
                arrivals.reserveCapacity(path.count)
                departures.reserveCapacity(path.count)
            }
            for (i, point) in path.enumerated() {
                let v = Vec(x: Double(point.x) / pitch.x, y: Double(point.y) / pitch.y)
                if let last = fullRaw.last {
                    let step = SwipeDecoder.distance(last, v)
                    if step <= 1e-4 {
                        if let validTimes {
                            departures[departures.count - 1] = max(departures[departures.count - 1], validTimes[i])
                        }
                        continue
                    }
                }
                fullRaw.append(v)
                if let validTimes {
                    let clamped = max(validTimes[i], departures.last ?? validTimes[i])
                    arrivals.append(clamped)
                    departures.append(clamped)
                }
            }
            guard fullRaw.count >= 2 else { return nil }

            let stripped = SwipeDecoder.extractLoops(fullRaw, arrivals: arrivals, departures: departures)
            let clean = stripped.clean
            var spans = [Double](repeating: 0, count: max(1, clean.count - 1))
            var totalLength = 0.0
            for idx in 1..<clean.count {
                let d = SwipeDecoder.distance(clean[idx - 1], clean[idx])
                spans[idx - 1] = d
                totalLength += d
            }
            guard clean.count >= 2, totalLength > 0 else { return nil }

            var resampled = [Vec](repeating: Vec(x: 0, y: 0), count: p.samples)
            clean.withUnsafeBufferPointer { rBuf in
                spans.withUnsafeBufferPointer { sBuf in
                    resampled.withUnsafeMutableBufferPointer { outBuf in
                        SwipeDecoder.resamplePtr(
                            rBuf.baseAddress!, spans: sBuf.baseAddress!,
                            count: clean.count, samples: p.samples, length: totalLength, out: outBuf.baseAddress!
                        )
                    }
                }
            }
            let duration = (stripped.departures.last ?? 0) - (stripped.arrivals.first ?? 0)
            let isTimed = validTimes != nil && duration > 0.02
            var foundRepeats = stripped.loops
            if isTimed {
                SwipeDecoder.appendDwellRepeats(
                    clean, arrivals: stripped.arrivals, departures: stripped.departures,
                    length: totalLength, into: &foundRepeats
                )
            }
            raw = clean
            length = totalLength
            points = resampled
            shape = SwipeDecoder.normalized(resampled)
            timed = isTimed
            repeats = foundRepeats
            evidence = SwipeDecoder.evidence(clean, spans: spans, times: isTimed ? stripped.arrivals : nil, length: totalLength, parameters: p)
        }
    }

    /// Collapses single-key micro-loops (diameter <= 0.85 pitches, 2D breadth >= 0.08 pitches,
    /// cumulative turn >= ~195 degrees) out of raw so they neither stretch length nor warp
    /// resampled geometry, returning the clean base stroke and a RepeatSite for each loop.
    static func extractLoops(
        _ raw: [Vec],
        arrivals: [Double],
        departures: [Double]
    ) -> (clean: [Vec], arrivals: [Double], departures: [Double], loops: [RepeatSite]) {
        guard raw.count >= 5 else { return (raw, arrivals, departures, []) }
        let hasTimes = arrivals.count == raw.count
        var clean: [Vec] = []
        var cleanArr: [Double] = []
        var cleanDep: [Double] = []
        var loops: [RepeatSite] = []
        clean.reserveCapacity(raw.count)

        func push(_ v: Vec, arr: Double, dep: Double) {
            if let last = clean.last, distance(last, v) <= 1e-4 {
                if hasTimes { cleanDep[cleanDep.count - 1] = max(cleanDep[cleanDep.count - 1], dep) }
                return
            }
            clean.append(v)
            if hasTimes {
                cleanArr.append(arr)
                cleanDep.append(dep)
            }
        }

        var i = 0
        while i < raw.count {
            push(raw[i], arr: hasTimes ? arrivals[i] : 0, dep: hasTimes ? departures[i] : 0)
            var bestJ = -1
            var bestTurn = 0.0
            var bestAnchor = raw[i]
            let startsTurning: Bool = {
                guard i > 0, i + 2 < raw.count else { return true }
                let a = Vec(x: raw[i + 1].x - raw[i].x, y: raw[i + 1].y - raw[i].y)
                let b = Vec(x: raw[i + 2].x - raw[i + 1].x, y: raw[i + 2].y - raw[i + 1].y)
                let prev = Vec(x: raw[i].x - raw[i - 1].x, y: raw[i].y - raw[i - 1].y)
                let t0 = atan2(abs(prev.x * a.y - prev.y * a.x), prev.x * a.x + prev.y * a.y)
                let t1 = atan2(abs(a.x * b.y - a.y * b.x), a.x * b.x + a.y * b.y)
                return max(t0, t1) >= 0.18
            }()
            if startsTurning, i + 4 < raw.count {
                var arc = 0.0
                var minX = raw[i].x, maxX = raw[i].x
                var minY = raw[i].y, maxY = raw[i].y
                var sx = raw[i].x, sy = raw[i].y
                var turnSum = 0.0
                for j in (i + 1)..<raw.count {
                    arc += distance(raw[j - 1], raw[j])
                    if arc > 2.6 { break }
                    let v = raw[j]
                    minX = min(minX, v.x); maxX = max(maxX, v.x)
                    minY = min(minY, v.y); maxY = max(maxY, v.y)
                    if max(maxX - minX, maxY - minY) > 0.85 { break }
                    sx += v.x; sy += v.y
                    if j >= i + 2 {
                        let a = Vec(x: raw[j - 1].x - raw[j - 2].x, y: raw[j - 1].y - raw[j - 2].y)
                        let b = Vec(x: v.x - raw[j - 1].x, y: v.y - raw[j - 1].y)
                        turnSum += atan2(abs(a.x * b.y - a.y * b.x), a.x * b.x + a.y * b.y)
                    }
                    if j >= i + 3,
                       min(maxX - minX, maxY - minY) >= 0.08,
                       arc >= 0.45,
                       turnSum >= 3.4,
                       distance(raw[i], v) <= 0.55 {
                        bestJ = j
                        bestTurn = turnSum
                        let cnt = Double(j - i + 1)
                        let mid = Vec(x: 0.5 * (raw[i].x + v.x), y: 0.5 * (raw[i].y + v.y))
                        bestAnchor = Vec(x: 0.5 * (mid.x + sx / cnt), y: 0.5 * (mid.y + sy / cnt))
                    }
                }
            }
            if bestJ > i {
                let strength = min(1.0, max(0.35, (bestTurn - 3.0) / 2.2))
                loops.append(RepeatSite(point: bestAnchor, strength: strength))
                if hasTimes {
                    cleanDep[cleanDep.count - 1] = max(cleanDep[cleanDep.count - 1], departures[bestJ])
                }
                i = bestJ
                if distance(clean[clean.count - 1], raw[bestJ]) <= 1e-4 {
                    i += 1
                    continue
                }
            } else {
                i += 1
            }
        }
        if clean.count < 2 { return (raw, arrivals, departures, loops) }
        return (clean, cleanArr, cleanDep, loops)
    }

    /// Detects deliberate stationary holds at the start key, end key, or geometric corners
    /// (>= 30 degree bend), leaving straight-through single-letter pauses untouched.
    static func appendDwellRepeats(
        _ raw: [Vec],
        arrivals: [Double],
        departures: [Double],
        length: Double,
        into repeats: inout [RepeatSite]
    ) {
        guard raw.count >= 2, arrivals.count == raw.count, departures.count == raw.count else { return }
        var paces: [Double] = []
        paces.reserveCapacity(raw.count)
        for i in 1..<raw.count {
            let ds = distance(raw[i - 1], raw[i])
            let dt = arrivals[i] - departures[i - 1]
            if ds > 0.02, dt >= 0 { paces.append(dt / ds) }
        }
        guard !paces.isEmpty else { return }
        paces.sort()
        let medianPace = paces[paces.count / 2]
        guard medianPace > 1e-4 else { return }

        func addSite(at point: Vec, excessSeconds: Double) {
            let holdPitches = excessSeconds / medianPace
            guard excessSeconds >= 0.065, holdPitches >= 1.35 else { return }
            guard repeats.allSatisfy({ distance($0.point, point) > 0.65 }) else { return }
            let strength = min(1.0, max(0.35, (holdPitches - 1.15) / 1.0))
            repeats.append(RepeatSite(point: point, strength: strength))
        }

        // 1. End-key hold before lift.
        let endIdx = raw.count - 1
        var loEnd = endIdx
        var endArc = 0.0
        while loEnd > 0 {
            let d = distance(raw[loEnd - 1], raw[endIdx])
            if d > 0.35 { break }
            endArc += distance(raw[loEnd - 1], raw[loEnd])
            loEnd -= 1
        }
        addSite(at: raw[endIdx], excessSeconds: (departures[endIdx] - arrivals[loEnd]) - endArc * medianPace)

        // 2. Start-key hold before launch (including first departure step).
        let hiStart = min(raw.count - 1, 1)
        let startArc = distance(raw[0], raw[hiStart])
        addSite(at: raw[0], excessSeconds: (arrivals[hiStart] - arrivals[0]) - startArc * medianPace)

        // 3. Interior corner holds (angle >= 30 degrees; straight-through keys stay for single-letter pauses).
        let cosCorner = cos(30.0 * .pi / 180.0)
        for k in 1..<(raw.count - 1) {
            var lo = k
            var backArc = 0.0
            while lo > 0, backArc < 0.25 {
                backArc += distance(raw[lo - 1], raw[lo])
                lo -= 1
            }
            var hi = k
            var fwdArc = 0.0
            while hi < raw.count - 1, fwdArc < 0.25 {
                fwdArc += distance(raw[hi], raw[hi + 1])
                hi += 1
            }
            let a = Vec(x: raw[k].x - raw[lo].x, y: raw[k].y - raw[lo].y)
            let b = Vec(x: raw[hi].x - raw[k].x, y: raw[hi].y - raw[k].y)
            let la = (a.x * a.x + a.y * a.y).squareRoot(), lb = (b.x * b.x + b.y * b.y).squareRoot()
            guard la > 0.05, lb > 0.05, (a.x * b.x + a.y * b.y) / (la * lb) <= cosCorner else { continue }
            let nextStep = min(raw.count - 1, k + 1)
            let stepArc = distance(raw[k], raw[nextStep])
            let localExcess = (departures[k] - arrivals[k]) + max(0, (arrivals[nextStep] - departures[k]) - stepArc * medianPace)
            addSite(at: raw[k], excessSeconds: localExcess)
        }
    }

    static func repeatBonus(
        _ vertices: UnsafePointer<Vec>,
        count m: Int,
        mask: UInt64,
        repeats: [RepeatSite],
        bonus: Double
    ) -> Double {
        var total = 0.0
        for site in repeats {
            var bestV = -1
            var bestD2 = Double.infinity
            for v in 0..<m {
                let d2 = squared(vertices[v], site.point)
                if d2 < bestD2 {
                    bestD2 = d2
                    bestV = v
                }
            }
            guard bestV >= 0, bestD2 <= 0.75 * 0.75, (mask & (1 &<< UInt64(bestV))) != 0 else { continue }
            total += bonus * site.strength * exp(-bestD2 / (2 * 0.42 * 0.42))
        }
        return total
    }

    /// A point where the finger turned or slowed: a key it meant, most likely. strength is 0 to 1.
    struct Evidence: Equatable, Sendable {
        var point: Vec
        var strength: Double
    }

    static func evidence(
        _ raw: [Vec],
        spans: [Double],
        times: [Double]?,
        length: Double,
        parameters p: Parameters
    ) -> [Evidence] {
        let count = Int(length / p.evidenceStep) + 1
        guard count >= 5 else { return [] }
        var points = [Vec](repeating: Vec(x: 0, y: 0), count: count)
        raw.withUnsafeBufferPointer { rBuf in
            spans.withUnsafeBufferPointer { sBuf in
                points.withUnsafeMutableBufferPointer { outBuf in
                    resamplePtr(
                        rBuf.baseAddress!, spans: sBuf.baseAddress!,
                        count: raw.count, samples: count, length: length, out: outBuf.baseAddress!
                    )
                }
            }
        }
        let step = length / Double(count - 1)
        var score = [Double](repeating: 0, count: count)
        let k = max(1, Int((p.turnWindow / step).rounded()))
        if count > 2 * k {
            for i in k..<(count - k) {
                let a = Vec(x: points[i].x - points[i - k].x, y: points[i].y - points[i - k].y)
                let b = Vec(x: points[i + k].x - points[i].x, y: points[i + k].y - points[i].y)
                let angle = atan2(abs(a.x * b.y - a.y * b.x), a.x * b.x + a.y * b.y) * 180 / .pi
                score[i] = min(1, max(0, (angle - p.turnFrom) / (p.turnFull - p.turnFrom)))
            }
        }
        let guardCount = Int((p.evidenceGuard / step).rounded(.up))
        guard count > 2 * guardCount + 1 else { return [] }
        if let times {
            var at = [Double](repeating: 0, count: count)
            var segment = 0
            var walked = 0.0
            var span = spans[0]
            for i in 0..<count {
                let target = step * Double(i)
                while walked + span < target, segment < raw.count - 2 {
                    walked += span
                    segment += 1
                    span = spans[segment]
                }
                let t = span > 0 ? min(1, max(0, (target - walked) / span)) : 0
                at[i] = times[segment] + t * (times[min(segment + 1, raw.count - 1)] - times[segment])
            }
            let w = max(1, Int((p.dwellWindow / step).rounded()))
            var perPitch = [Double](repeating: 0, count: count)
            for i in 0..<count {
                let lo = max(0, i - w), hi = min(count - 1, i + w)
                perPitch[i] = (at[hi] - at[lo]) / (step * Double(hi - lo))
            }
            var middle = Array(perPitch[guardCount..<(count - guardCount)])
            middle.sort()
            let median = middle[middle.count / 2]
            if median > 0 {
                let from = log(p.dwellFrom), full = log(p.dwellFull)
                for i in guardCount..<(count - guardCount) where perPitch[i] > 0 {
                    let dwell = min(1, max(0, (log(perPitch[i] / median) - from) / (full - from)))
                    score[i] = max(score[i], dwell)
                }
            }
        }
        let spacing = max(1, Int((p.evidenceSpacing / step).rounded()))
        var order = Array(guardCount..<(count - guardCount)).filter { score[$0] >= p.evidenceFloor }
        order.sort { score[$0] != score[$1] ? score[$0] > score[$1] : $0 < $1 }
        var taken: [Int] = []
        for i in order where taken.allSatisfy({ abs($0 - i) >= spacing }) {
            taken.append(i)
        }
        taken.sort()
        return taken.map { Evidence(point: points[$0], strength: score[$0]) }
    }

    static func evidenceCost(
        _ keys: UnsafePointer<Vec>,
        count m: Int,
        gesture: Gesture,
        parameters p: Parameters,
        rowA: inout [Double],
        rowB: inout [Double]
    ) -> Double {
        let evidence = gesture.evidence
        let n = evidence.count
        guard m >= 2 else { return 0 }
        let reach = p.evidenceReach * p.evidenceReach
        let spread = 2 * p.evidenceSigma * p.evidenceSigma
        let straight = cos(p.straightAngle * .pi / 180)
        func missing(_ i: Int) -> Double {
            guard i > 0, i < m - 1 else { return 0 }
            let a = Vec(x: keys[i].x - keys[i - 1].x, y: keys[i].y - keys[i - 1].y)
            let b = Vec(x: keys[i + 1].x - keys[i].x, y: keys[i + 1].y - keys[i].y)
            let la = (a.x * a.x + a.y * a.y).squareRoot(), lb = (b.x * b.x + b.y * b.y).squareRoot()
            guard la > 1e-6, lb > 1e-6 else { return 0 }
            let goesStraight = (a.x * b.x + a.y * b.y) / (la * lb) >= straight
            return goesStraight ? (gesture.timed ? p.straightKeyCost : 0) : p.cornerKeyCost
        }
        func accounts(_ i: Int, _ j: Int) -> Double {
            let d = squared(keys[i], evidence[j].point)
            return d <= reach ? d / spread : .infinity
        }
        func unexplained(_ j: Int) -> Double { p.unexplainedCost * evidence[j].strength }
        rowA[0] = 0
        for j in 0..<n { rowA[j + 1] = rowA[j] + min(unexplained(j), accounts(0, j)) }
        for i in 1..<m {
            let skip = missing(i)
            rowB[0] = rowA[0] + skip
            for j in 0..<n {
                let near = accounts(i, j)
                var best = rowA[j + 1] + skip
                best = min(best, rowA[j] + near)
                best = min(best, rowB[j] + min(unexplained(j), near))
                rowB[j + 1] = best
            }
            swap(&rowA, &rowB)
        }
        return rowA[n]
    }
}
