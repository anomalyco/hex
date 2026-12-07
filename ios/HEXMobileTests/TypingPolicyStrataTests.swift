import UIKit
import XCTest
@testable import HEX

/// Read-only replay of the independently authored policy strata. Opt in with
/// TEST_RUNNER_HEX_H1_SUITES=<tools/typing-lm/eval-suites> and HEX_H1_OUTPUT=<json>.
@MainActor
final class TypingPolicyStrataTests: XCTestCase {
    private struct Item: Decodable {
        let id: String
        let category: String
        let typed: String
        let focus_index: Int
        let focus_typed: String
        let focus_expected: String
    }

    func testPolicyStrata() throws {
        let env = ProcessInfo.processInfo.environment
        guard let folder = env["HEX_H1_SUITES"], let output = env["HEX_H1_OUTPUT"] else {
            throw XCTSkip("set HEX_H1_SUITES and HEX_H1_OUTPUT for policy-strata measurements")
        }
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: KeyboardLayout(width: 402)))
        var report: [String: [[String: Any]]] = [:]
        for suite in ["false-correction-traps-en", "missed-space-en", "contested-context-en"] {
            let data = try String(contentsOfFile: folder + "/" + suite + ".jsonl", encoding: .utf8)
            for line in data.split(separator: "\n") {
                let item = try JSONDecoder().decode(Item.self, from: Data(line.utf8))
                let ac = AutocorrectEngine(checker: SystemTextChecker(), learnedWords: LearnedWordsStore(defaults: nil))
                ac.decoder = TypingDecoder(model: model)
                ac.decoderKeys = keys
                ac.decoderTaps = item.focus_typed.lowercased().compactMap { keys.centres[$0] }
                let words = item.typed.split(separator: " ").map(String.init)
                let before = words.prefix(item.focus_index + 1).joined(separator: " ")
                let fix = ac.replacementOnSpace(beforeInput: before, field: .text, autocorrectionType: .default)
                var actual = fix?.replacement ?? item.focus_typed
                let revisedBefore = fix.map { String(before.dropLast($0.original.count)) + $0.replacement } ?? before
                if !actual.contains(" "), !item.focus_typed.contains("'"), item.focus_index + 1 < words.count,
                   let revision = ac.revision(of: actual, before: revisedBefore, next: words[item.focus_index + 1],
                                              field: .text, autocorrectionType: .default) {
                    actual = revision
                }
                report[suite, default: []].append([
                    "id": item.id, "category": item.category, "typed": item.focus_typed,
                    "expected": item.focus_expected, "actual": actual,
                    "correct": actual.lowercased() == item.focus_expected.lowercased(),
                ])
                if item.focus_expected == item.focus_typed {
                    XCTAssertEqual(actual.lowercased(), item.focus_typed.lowercased(), "literal trap: \(item.id)")
                }
            }
            let rows = report[suite]!
            print("H1 strata \(suite): \(rows.filter { $0["correct"] as? Bool == true }.count)/\(rows.count)")
        }
        try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys, .prettyPrinted])
            .write(to: URL(fileURLWithPath: output))
    }
}

