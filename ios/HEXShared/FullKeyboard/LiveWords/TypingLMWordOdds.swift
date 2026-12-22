import Accelerate
import Foundation

/// The neural typing model's tokens that begin a word, in the word list's letter codes and
/// order: the ones starting with some letters are one range. Case, accents without a key and
/// apostrophes are read as the live decoder types them. Built once a model, off the keystroke.
nonisolated final class TypingLMWordTable: TypingDecoderWords, Sendable {
    /// What a table is built for. `keyed`: the letters with a key of their own; any other
    /// reads as its base letter. `blocked`: words never offered, left out.
    struct Request: Equatable, Sendable {
        let model: TypingDecoderModel
        let keyed: Set<UInt8>
        let blocked: Set<Int>

        static func == (a: Request, b: Request) -> Bool {
            a.model === b.model && a.keyed == b.keyed && a.blocked == b.blocked
        }
    }

    let ids: [Int32]
    private let offsets: [UInt32]
    private let codes: [UInt8]

    init(tokenizer: TypingLMTokenizer, request: Request) {
        let model = request.model
        let never = Set(request.blocked.map { model.word($0) })
        var entries: [(codes: [UInt8], id: Int32)] = []
        for id in 0..<Int32(tokenizer.vocabSize) {
            guard let text = tokenizer.text(of: id), text.first == " ", text.count > 1 else { continue }
            let word = text.dropFirst().lowercased()
            guard !never.contains(word) else { continue }
            var letters: [UInt8] = []
            var reads = true
            for character in word where character != "'" {
                guard let code = model.codes[character] else { reads = false; break }
                letters.append(request.keyed.contains(code) ? code : model.baseCodes[Int(code)])
            }
            if reads, !letters.isEmpty { entries.append((letters, id)) }
        }
        entries.sort { $0.codes.lexicographicallyPrecedes($1.codes) }
        ids = entries.map(\.id)
        codes = entries.flatMap(\.codes)
        var offsets: [UInt32] = [0]
        for entry in entries { offsets.append(offsets.last! + UInt32(entry.codes.count)) }
        self.offsets = offsets
    }

    var wordCount: Int { ids.count }
    func length(_ i: Int) -> Int { Int(offsets[i + 1] - offsets[i]) }
    func byte(_ i: Int, _ depth: Int) -> Int {
        let at = Int(offsets[i]) + depth
        return at < Int(offsets[i + 1]) ? Int(codes[at]) : -1
    }
}

/// One boundary's odds for the word after it, added up over `table`'s order.
nonisolated struct TypingLMWordOdds: Sendable {
    let table: TypingLMWordTable
    private let sums: [Double]

    /// `odds`: ln P of every token, by id.
    init(table: TypingLMWordTable, odds: [Float16]) {
        self.table = table
        var values = table.ids.map { Float(odds[Int($0)]) }
        var count = Int32(values.count)
        values.withUnsafeMutableBufferPointer { vvexpf($0.baseAddress!, $0.baseAddress!, &count) }
        var sums = [Double](repeating: 0, count: values.count + 1)
        for i in values.indices { sums[i + 1] = sums[i] + Double(values[i]) }
        self.sums = sums
    }

    func share(_ lo: Int, _ hi: Int) -> Double { sums[hi] - sums[lo] }

    /// The share of the tokens in `lo..<hi` that end at `depth` letters: the first few, one for
    /// each way the word is written.
    func wholeShare(_ lo: Int, _ hi: Int, depth: Int) -> Double {
        var end = lo
        while end < hi, table.length(end) == depth { end += 1 }
        return share(lo, end)
    }
}
