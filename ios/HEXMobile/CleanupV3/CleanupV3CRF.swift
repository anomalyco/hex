import Foundation

/// Post-CRF structural action class (`src/dictation/cleanup/v2/decode.rs::Action`).
nonisolated enum CleanupV3Action: Equatable, Sendable {
    case keep
    case deleteFiller
    case deleteOpener
    case deleteRestart
    case deleteCorrection

    var isDelete: Bool {
        self != .keep
    }

    static func fromState(_ state: Int) -> CleanupV3Action {
        switch state {
        case 0: .keep
        case 1, 2: .deleteOpener
        case 3...6: .deleteFiller
        case 7...10: .deleteRestart
        default: .deleteCorrection
        }
    }
}

/// Schema-3 linear-chain CRF with exact span-level posterior gating (`src/dictation/cleanup/v2/crf.rs`).
nonisolated struct CleanupV3CRF: Equatable, Sendable, Decodable {
    static let actionNames = [
        "KEEP",
        "B_OPENER",
        "I_OPENER",
        "S_FILLER",
        "B_FILLER",
        "I_FILLER",
        "E_FILLER",
        "S_RESTART",
        "B_RESTART",
        "I_RESTART",
        "E_RESTART",
        "B_REPARANDUM",
        "I_REPARANDUM",
        "B_CUE",
        "I_CUE",
    ]

    var start: [Double]
    var end: [Double]
    var trans: [[Double]]

    static func zeros(size: Int) -> CleanupV3CRF {
        CleanupV3CRF(
            start: [Double](repeating: 0, count: size),
            end: [Double](repeating: 0, count: size),
            trans: [[Double]](repeating: [Double](repeating: 0, count: size), count: size)
        )
    }

    func validate(expectedSize n: Int) throws {
        guard start.count == n,
              end.count == n,
              trans.count == n,
              trans.allSatisfy({ $0.count == n && $0.allSatisfy(\.isFinite) }),
              start.allSatisfy(\.isFinite),
              end.allSatisfy(\.isFinite) else {
            throw CleanupV3Config.ConfigError.invalid("invalid cleanup CRF dimensions or non-finite weights")
        }
    }

    func viterbi(_ emissions: [[Float]]) -> [Int] {
        guard !emissions.isEmpty else { return [] }
        let n = start.count
        var prev = (0..<n).map { j in start[j] + Double(emissions[0][j]) }
        var back = [[Int]](repeating: [Int](repeating: 0, count: n), count: emissions.count)

        for t in 1..<emissions.count {
            let row = emissions[t]
            var next = [Double](repeating: -.infinity, count: n)
            for j in 0..<n {
                let from = Self.argmax((0..<n).map { i in prev[i] + trans[i][j] })
                back[t][j] = from
                next[j] = prev[from] + trans[from][j] + Double(row[j])
            }
            prev = next
        }

        var path = [Int](repeating: 0, count: emissions.count)
        let last = path.count - 1
        path[last] = Self.argmax((0..<n).map { i in prev[i] + end[i] })
        for t in stride(from: last, through: 1, by: -1) {
            path[t - 1] = back[t][path[t]]
        }
        return path
    }

    private func forward(_ row: [Float], prev: [Double], deleted: Bool) -> [Double] {
        let n = start.count
        return (0..<n).map { j in
            if deleted && j == 0 {
                return -.infinity
            }
            return Double(row[j]) + Self.lse((0..<n).map { i in prev[i] + trans[i][j] })
        }
    }

    func gated(_ emissions: [[Float]], floor: Double) -> [Int] {
        var path = viterbi(emissions)
        guard !path.isEmpty else { return path }
        let count = path.count
        let n = start.count

        var alpha = [[Double]](repeating: [Double](repeating: -.infinity, count: n), count: count)
        alpha[0] = (0..<n).map { j in start[j] + Double(emissions[0][j]) }
        for t in 1..<count {
            alpha[t] = forward(emissions[t], prev: alpha[t - 1], deleted: false)
        }

        var beta = [[Double]](repeating: [Double](repeating: -.infinity, count: n), count: count)
        beta[count - 1] = end
        if count >= 2 {
            for t in stride(from: count - 2, through: 0, by: -1) {
                beta[t] = (0..<n).map { i in
                    Self.lse((0..<n).map { j in
                        trans[i][j] + Double(emissions[t + 1][j]) + beta[t + 1][j]
                    })
                }
            }
        }

        let z = Self.lse((0..<n).map { i in alpha[count - 1][i] + end[i] })
        guard z.isFinite else {
            return [Int](repeating: 0, count: count)
        }

        var a = 0
        while a < count {
            if path[a] == 0 {
                a += 1
                continue
            }
            var b = a
            while b < count && path[b] != 0 {
                b += 1
            }
            var restricted = alpha[a]
            restricted[0] = -.infinity
            if a + 1 < b {
                for row in emissions[(a + 1)..<b] {
                    restricted = forward(row, prev: restricted, deleted: true)
                }
            }
            let mass = Self.lse((1..<n).map { j in restricted[j] + beta[b - 1][j] })
            if exp(mass - z) < floor {
                for index in a..<b {
                    path[index] = 0
                }
            }
            a = b
        }
        return path
    }

    private static func argmax(_ values: [Double]) -> Int {
        var bestIndex = 0
        var bestValue = -Double.infinity
        for (index, value) in values.enumerated() where value > bestValue {
            bestIndex = index
            bestValue = value
        }
        return bestIndex
    }

    private static func lse(_ values: [Double]) -> Double {
        var acc = -Double.infinity
        for value in values {
            if acc == -.infinity {
                acc = value
            } else if value != -.infinity {
                acc = max(acc, value) + log1p(exp(-abs(acc - value)))
            }
        }
        return acc
    }

    private static func begins(_ j: Int) -> Bool {
        j == 0 || j == 1 || j == 3 || j == 4 || j == 7 || j == 8 || j == 11
    }

    static func actionAllowed(_ i: Int, _ j: Int) -> Bool {
        switch i {
        case 4, 5:
            j == 5 || j == 6
        case 8, 9:
            j == 9 || j == 10
        case 11, 12:
            j == 12 || j == 13
        case 1, 2:
            j == 2 || begins(j)
        case 13, 14:
            j == 14 || begins(j)
        default:
            begins(j)
        }
    }

    static func actionCRF(_ weights: CleanupV3CRF, keepBias: Double) -> CleanupV3CRF {
        var crf = weights
        for j in 0..<15 {
            crf.start[j] = begins(j) ? (crf.start[j] - (j != 0 ? keepBias : 0)) : -.infinity
            if j == 4 || j == 5 || j == 8 || j == 9 || j == 11 || j == 12 {
                crf.end[j] = -.infinity
            }
            for i in 0..<15 {
                crf.trans[i][j] = actionAllowed(i, j)
                    ? (crf.trans[i][j] - (i == 0 && j != 0 ? keepBias : 0))
                    : -.infinity
            }
        }
        return crf
    }

    static func spanCRF() -> CleanupV3CRF {
        var crf = CleanupV3CRF.zeros(size: 11)
        for j in stride(from: 2, to: 11, by: 2) {
            crf.start[j] = -.infinity
            for i in 0..<11 where i != j && i != j - 1 {
                crf.trans[i][j] = -.infinity
            }
        }
        return crf
    }
}