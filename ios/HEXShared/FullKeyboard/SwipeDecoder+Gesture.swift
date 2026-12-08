import CoreGraphics
import Foundation

nonisolated extension SwipeDecoder {
    /// A local micro-loop or deliberate key-hold signaling a repeated letter ("too", "off", "poll").
    struct RepeatSite: Equatable, Sendable {
        var point: Vec
        var strength: Double
        var isLoop = false
    }

    struct Gesture {
        var raw: [Vec] = []
        var length = 0.0
        var points: [Vec]
        var shape: [Vec]
        var evidence: [Evidence] = []
        var repeats: [RepeatSite] = []
        var kinematics: StrokeKinematics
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

            let stripped = SwipeDecoder.extractLoops(fullRaw, arrivals: arrivals, departures: departures, maxExtentLimit: p.loopMaxExtent)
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
            let strokeKin = SwipeDecoder.computeStrokeKinematics(
                clean, spans: spans, arrivals: stripped.arrivals, departures: stripped.departures,
                totalLength: totalLength, timed: isTimed, parameters: p
            )
            var foundRepeats = stripped.loops
            if isTimed {
                SwipeDecoder.appendDwellRepeats(
                    clean, arrivals: stripped.arrivals, departures: stripped.departures,
                    medianDt: strokeKin.medianDt, parameters: p, into: &foundRepeats
                )
            }
            raw = clean
            length = totalLength
            points = resampled
            shape = SwipeDecoder.normalized(resampled)
            timed = isTimed
            kinematics = strokeKin
            repeats = foundRepeats
            evidence = SwipeDecoder.evidence(clean, spans: spans, times: isTimed ? stripped.arrivals : nil, length: totalLength, parameters: p)
        }
    }

    /// Collapses verified single-key micro-loops out of `raw` so they neither stretch length nor
    /// warp resampled geometry. Evaluated on spatially thinned points (0.08-pitch spacing) with
    /// signed consistent winding (>= 5.2 rad, i.e. ~298°), unconditional enclosed area (>= 0.05
    /// sq pitches), isoperimetric compactness (>= 0.50), and tight closure (<= 0.25 pitches) so
    /// 180° hairpins, slow glides, and 120/240 Hz digitizer jitter never delete corners or emit
    /// false double-letter bonuses. Setting `maxExtentLimit <= 0` disables loop extraction.
    static func extractLoops(
        _ raw: [Vec],
        arrivals: [Double],
        departures: [Double],
        maxExtentLimit: Double = 0.85
    ) -> (clean: [Vec], arrivals: [Double], departures: [Double], loops: [RepeatSite]) {
        guard maxExtentLimit > 0, raw.count >= 5 else { return (raw, arrivals, departures, []) }
        let hasTimes = arrivals.count == raw.count
        let thinStep = 0.08
        let minBreadth = 0.16
        let minArc = 0.65
        let minSignedTurn = 5.2
        let minMonotonicity = 0.80
        let minEnclosedArea = 0.05
        let minCompactness = 0.50
        let maxCloseRadius = 0.25
        let maxCloseRatio = 0.55

        var thin: [Int] = [0]
        thin.reserveCapacity(raw.count)
        for idx in 1..<raw.count {
            if distance(raw[idx], raw[thin[thin.count - 1]]) >= thinStep {
                thin.append(idx)
            }
        }
        if let lastThin = thin.last, lastThin < raw.count - 1,
           distance(raw[raw.count - 1], raw[lastThin]) >= thinStep * 0.5 {
            thin.append(raw.count - 1)
        }
        guard thin.count >= 5 else { return (raw, arrivals, departures, []) }

        var verified: [(startRaw: Int, endRaw: Int, site: RepeatSite)] = []
        var a = 0
        while a + 4 < thin.count {
            let startRaw = thin[a]
            let p0 = raw[startRaw]
            var arc = 0.0
            var minX = p0.x, maxX = p0.x
            var minY = p0.y, maxY = p0.y
            var sx = p0.x, sy = p0.y
            var signedTurn = 0.0
            var unsignedTurn = 0.0
            var shoelace = 0.0
            var bestB = -1
            var bestTurn = 0.0
            var bestClose = Double.infinity
            var bestAnchor = p0

            for b in (a + 1)..<thin.count {
                let prev = raw[thin[b - 1]]
                let curr = raw[thin[b]]
                arc += distance(prev, curr)
                if arc > 3.2 { break }
                shoelace += (prev.x - p0.x) * (curr.y - p0.y) - (curr.x - p0.x) * (prev.y - p0.y)
                minX = min(minX, curr.x); maxX = max(maxX, curr.x)
                minY = min(minY, curr.y); maxY = max(maxY, curr.y)
                let maxExtent = max(maxX - minX, maxY - minY)
                if maxExtent > maxExtentLimit { break }
                sx += curr.x; sy += curr.y
                if b >= a + 2 {
                    let prevPrev = raw[thin[b - 2]]
                    let ux = prev.x - prevPrev.x, uy = prev.y - prevPrev.y
                    let vx = curr.x - prev.x, vy = curr.y - prev.y
                    let ang = atan2(ux * vy - uy * vx, ux * vx + uy * vy)
                    signedTurn += ang
                    unsignedTurn += abs(ang)
                }
                guard b >= a + 4 else { continue }
                let absTurn = abs(signedTurn)
                let minExtent = min(maxX - minX, maxY - minY)
                let closeDist = distance(p0, curr)
                let enclosedArea = 0.5 * abs(shoelace)
                let perimeter = arc + closeDist
                let compactness = perimeter > 1e-4 ? (4.0 * .pi * enclosedArea) / (perimeter * perimeter) : 0
                if minExtent >= minBreadth,
                   arc >= minArc,
                   absTurn >= minSignedTurn,
                   unsignedTurn > 1e-6,
                   absTurn >= minMonotonicity * unsignedTurn,
                   enclosedArea >= minEnclosedArea,
                   compactness >= minCompactness,
                   closeDist <= min(maxCloseRadius, maxCloseRatio * maxExtent) {
                    if bestB < 0 || closeDist < bestClose || absTurn >= bestTurn + 0.8 {
                        bestB = b
                        bestTurn = absTurn
                        bestClose = closeDist
                        let cnt = Double(b - a + 1)
                        let mid = Vec(x: 0.5 * (p0.x + curr.x), y: 0.5 * (p0.y + curr.y))
                        bestAnchor = Vec(x: 0.5 * (mid.x + sx / cnt), y: 0.5 * (mid.y + sy / cnt))
                    }
                }
            }

            if bestB > a {
                let loR = thin[bestB]
                let hiR = (bestB + 1 < thin.count) ? thin[bestB + 1] : (raw.count - 1)
                var endRaw = loR
                var minReturn = distance(p0, raw[loR])
                if hiR > loR {
                    for r in (loR + 1)...hiR {
                        let d = distance(p0, raw[r])
                        if d < minReturn {
                            minReturn = d
                            endRaw = r
                        }
                    }
                }
                let strength = min(1.0, max(0.35, (bestTurn - 3.0) / 2.2))
                verified.append((startRaw, endRaw, RepeatSite(point: bestAnchor, strength: strength, isLoop: true)))
                var nextA = bestB
                while nextA < thin.count, thin[nextA] < endRaw { nextA += 1 }
                a = nextA
            } else {
                a += 1
            }
        }

        guard !verified.isEmpty else { return (raw, arrivals, departures, []) }

        var clean: [Vec] = []
        var cleanArr: [Double] = []
        var cleanDep: [Double] = []
        var loops: [RepeatSite] = []
        clean.reserveCapacity(raw.count)
        loops.reserveCapacity(verified.count)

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

        var vIdx = 0
        var r = 0
        while r < raw.count {
            if vIdx < verified.count, r == verified[vIdx].startRaw {
                let loop = verified[vIdx]
                push(raw[loop.startRaw], arr: hasTimes ? arrivals[loop.startRaw] : 0, dep: hasTimes ? departures[loop.endRaw] : 0)
                loops.append(loop.site)
                r = loop.endRaw
                vIdx += 1
            } else {
                push(raw[r], arr: hasTimes ? arrivals[r] : 0, dep: hasTimes ? departures[r] : 0)
                r += 1
            }
        }
        if clean.count < 2 { return (raw, arrivals, departures, loops) }
        return (clean, cleanArr, cleanDep, loops)
    }

    /// Detects deliberate stationary holds at the end key or non-hairpin interior corners
    /// (30–135 degree bends), rejecting touch-down hesitation, monotonic deceleration before
    /// lift-off, and smooth slowdown through hairpin reversals.
    static func appendDwellRepeats(
        _ raw: [Vec],
        arrivals: [Double],
        departures: [Double],
        medianDt: Double,
        parameters p: Parameters,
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
        let minExactHold = max(p.minHoldSeconds, p.minHoldDtMultiple * medianDt)
        // Multi-sample tremor/hover windows require a longer hold than a dead-still coalesced
        // point so gradual lift-off deceleration inside `endHoldRadius` does not false-positive.
        let minTremorHold = max(0.180, minExactHold)
        let maxWindowChord = 0.05
        let maxHalfDrift = 0.035

        func isStationaryWindow(_ lo: Int, _ hi: Int) -> Bool {
            guard hi > lo else { return true }
            guard distance(raw[lo], raw[hi]) <= maxWindowChord else { return false }
            let count = hi - lo + 1
            if count >= 4 {
                let mid = lo + count / 2
                var x1 = 0.0, y1 = 0.0, x2 = 0.0, y2 = 0.0
                for m in lo..<mid { x1 += raw[m].x; y1 += raw[m].y }
                for m in mid...hi { x2 += raw[m].x; y2 += raw[m].y }
                let n1 = Double(mid - lo), n2 = Double(hi - mid + 1)
                if distance(Vec(x: x1 / n1, y: y1 / n1), Vec(x: x2 / n2, y: y2 / n2)) > maxHalfDrift {
                    return false
                }
            }
            return true
        }

        func addSite(at point: Vec, excessSeconds: Double, requiredSeconds: Double) {
            let holdPitches = excessSeconds / medianPace
            guard excessSeconds >= requiredSeconds, holdPitches >= p.minHoldPitches else { return }
            guard repeats.allSatisfy({ distance($0.point, point) > 0.65 }) else { return }
            let strength = min(1.0, max(0.35, (holdPitches - 1.15) / 1.0))
            repeats.append(RepeatSite(point: point, strength: strength, isLoop: false))
        }

        let endIdx = raw.count - 1

        // 1. Stationary end-key hold before lift (coalesced point or tight non-drifting hover).
        let endSelfDwell = departures[endIdx] - arrivals[endIdx]
        if endSelfDwell >= minExactHold {
            addSite(at: raw[endIdx], excessSeconds: endSelfDwell, requiredSeconds: minExactHold)
        } else {
            var loEnd = endIdx
            while loEnd > 0, distance(raw[loEnd - 1], raw[endIdx]) <= p.endHoldRadius {
                loEnd -= 1
            }
            var m = loEnd
            while m < endIdx {
                if isStationaryWindow(m, endIdx) {
                    let excess = (departures[endIdx] - arrivals[m]) - distance(raw[m], raw[endIdx]) * medianPace
                    addSite(at: raw[endIdx], excessSeconds: excess, requiredSeconds: minTremorHold)
                    break
                }
                m += 1
            }
        }

        // 2. Interior corner holds (angle >= 30 degrees; smooth-through straight keys stay for
        // single-letter pauses, and hairpin reversals > 135 degrees ignore slow crawling/tremor).
        let cosMinCorner = cos(30.0 * .pi / 180.0)
        let cosMaxCorner = cos(135.0 * .pi / 180.0)
        for k in 1..<endIdx {
            var lo = k
            var backArc = 0.0
            while lo > 0, backArc < 0.25 {
                backArc += distance(raw[lo - 1], raw[lo])
                lo -= 1
            }
            var hi = k
            var fwdArc = 0.0
            while hi < endIdx, fwdArc < 0.25 {
                fwdArc += distance(raw[hi], raw[hi + 1])
                hi += 1
            }
            let a = Vec(x: raw[k].x - raw[lo].x, y: raw[k].y - raw[lo].y)
            let b = Vec(x: raw[hi].x - raw[k].x, y: raw[hi].y - raw[k].y)
            let la = (a.x * a.x + a.y * a.y).squareRoot(), lb = (b.x * b.x + b.y * b.y).squareRoot()
            guard la > 0.05, lb > 0.05 else { continue }
            let cosAngle = (a.x * b.x + a.y * b.y) / (la * lb)
            guard cosAngle <= cosMinCorner else { continue }
            let isHairpin = cosAngle < cosMaxCorner

            let selfDwell = departures[k] - arrivals[k]
            let stepArc = distance(raw[k], raw[k + 1])
            let stepDt = arrivals[k + 1] - departures[k]
            let stepGap = max(0, stepDt - stepArc * medianPace)
            // When the digitizer emits no events while the finger is dead still before moving on
            // normally (a real-sized step after a long quiet gap), count that gap as stationary.
            if stepArc >= 0.08, stepDt >= max(minExactHold, 8.0 * medianDt) {
                addSite(at: raw[k], excessSeconds: selfDwell + stepGap, requiredSeconds: minExactHold)
                continue
            }
            guard !isHairpin else { continue }
            if selfDwell >= minTremorHold {
                addSite(at: raw[k], excessSeconds: selfDwell, requiredSeconds: minTremorHold)
                continue
            }
            var wLo = k, wHi = k
            while wLo > 0, distance(raw[wLo - 1], raw[k]) <= p.endHoldRadius { wLo -= 1 }
            while wHi < endIdx, distance(raw[wHi + 1], raw[k]) <= p.endHoldRadius { wHi += 1 }
            if wHi > wLo, isStationaryWindow(wLo, wHi) {
                let excess = (departures[wHi] - arrivals[wLo]) - distance(raw[wLo], raw[wHi]) * medianPace
                addSite(at: raw[k], excessSeconds: excess, requiredSeconds: minTremorHold)
            }
        }
    }

    static func repeatScore(
        _ vertices: UnsafePointer<Vec>,
        count m: Int,
        mask: UInt64,
        repeats: [RepeatSite],
        bonus: Double
    ) -> Double {
        guard mask != 0 else { return 0 }
        var total = 0.0
        var remaining = mask
        while remaining != 0 {
            let targetV = remaining.trailingZeroBitCount
            remaining &= remaining - 1
            var bestCredit = 0.0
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
                if bestV == targetV, bestD2 <= 0.75 * 0.75 {
                    let credit = bonus * site.strength * exp(-bestD2 / (2 * 0.42 * 0.42))
                    if credit > bestCredit { bestCredit = credit }
                }
            }
            total += bestCredit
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
        guard count >= 6 else { return [] }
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
        let rawGuard = Int((p.evidenceGuard / step).rounded(.up))
        let guardCount = p.clampShortEvidenceGuard ? min(rawGuard, max(2, (count - 3) / 2)) : rawGuard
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

        return evidence.withUnsafeBufferPointer { evBuf in
            rowA.withUnsafeMutableBufferPointer { aBuf in
                rowB.withUnsafeMutableBufferPointer { bBuf in
                    let evPtr = evBuf.baseAddress
                    var prev = aBuf.baseAddress!
                    var curr = bBuf.baseAddress!

                    prev[0] = 0
                    var j0 = 0
                    while j0 < n {
                        let ev = evPtr![j0]
                        let unexp = p.unexplainedCost * ev.strength
                        let d = squared(keys[0], ev.point)
                        let near = d <= reach ? d / spread : .infinity
                        prev[j0 &+ 1] = prev[j0] + (unexp < near ? unexp : near)
                        j0 &+= 1
                    }

                    var i = 1
                    while i < m {
                        var skip = 0.0
                        if i < m &- 1 {
                            let ax = keys[i].x - keys[i &- 1].x, ay = keys[i].y - keys[i &- 1].y
                            let bx = keys[i &+ 1].x - keys[i].x, by = keys[i &+ 1].y - keys[i].y
                            let la = (ax * ax + ay * ay).squareRoot()
                            let lb = (bx * bx + by * by).squareRoot()
                            if la > 1e-6, lb > 1e-6 {
                                let goesStraight = (ax * bx + ay * by) / (la * lb) >= straight
                                if goesStraight {
                                    if gesture.timed {
                                        skip = p.straightKeyCost
                                    }
                                } else {
                                    skip = p.cornerKeyCost
                                }
                            }
                        }
                        curr[0] = prev[0] + skip
                        var j = 0
                        while j < n {
                            let ev = evPtr![j]
                            let d = squared(keys[i], ev.point)
                            let near = d <= reach ? d / spread : .infinity
                            let unexp = p.unexplainedCost * ev.strength
                            var best = prev[j &+ 1] + skip
                            let diag = prev[j] + near
                            if diag < best { best = diag }
                            let horiz = curr[j] + (unexp < near ? unexp : near)
                            if horiz < best { best = horiz }
                            curr[j &+ 1] = best
                            j &+= 1
                        }
                        swap(&prev, &curr)
                        i &+= 1
                    }
                    return prev[n]
                }
            }
        }
    }
}
