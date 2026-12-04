import Foundation

extension FullKeyboardEngine {
    /// Local log features only. Dictionary checks run only while recording is enabled.
    func correctionFeatures(from: String, to: String) -> [TypingLogField] {
        guard typingLog != nil else { return [] }
        let a = Array(from.lowercased()), b = Array(to.lowercased())
        func distance(spatial: Bool) -> Int {
            var previous = Array(0...b.count).map(Double.init)
            for (i, left) in a.enumerated() {
                var row = [Double(i + 1)]
                for (j, right) in b.enumerated() {
                    var substitution = left == right ? 0.0 : 1.0
                    if spatial, left != right,
                       let x = layout.keys.first(where: { $0.character == String(left) }),
                       let y = layout.keys.first(where: { $0.character == String(right) }) {
                        substitution = hypot(x.frame.midX - y.frame.midX, x.frame.midY - y.frame.midY)
                            / max(1, layout.letterWidth)
                    }
                    row.append(min(previous[j + 1] + 1, row[j] + 1, previous[j] + substitution))
                }
                previous = row
            }
            return Int(previous.last!.rounded())
        }
        func known(_ word: String) -> Bool {
            autocorrect.checker.isWordValid(word)
                || autocorrect.partner?.checker.isWordValid(word) == true
        }
        return [
            TypingLogField("editDist", .int(distance(spatial: false))),
            TypingLogField("keyDist", .int(distance(spatial: true))),
            TypingLogField("fromInDict", .bool(known(from))),
            TypingLogField("toInDict", .bool(known(to))),
            TypingLogField("partnerLanguage", .text(autocorrect.partner?.language.rawValue)),
        ]
    }
}
