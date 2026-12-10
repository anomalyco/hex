import Foundation
import XCTest
@testable import HEX

@MainActor
final class CompactValidWordsTests: XCTestCase {
    private func bundledURL() throws -> URL {
        let plugins = try XCTUnwrap(Bundle.main.builtInPlugInsURL)
        let keyboard = try XCTUnwrap(Bundle(url: plugins.appendingPathComponent("HEXKeyboard.appex")))
        return try XCTUnwrap(keyboard.url(forResource: "pl", withExtension: "validb"))
    }

    func testPolishMembershipAndOptionalExhaustiveSourceEquivalence() throws {
        let list = try XCTUnwrap(HexWordList.bundled("pl"))
        XCTAssertEqual(list.byteCount, 1_276_987)
        for word in ["aalborg", "aalborgiem", "aalborgu"] {
            XCTAssertTrue(list.contains(word), word)
        }
        for word in ["", "aalbor", "aalborgx", "qzxjvkq", "żżżżżż", "aalborg#"] {
            XCTAssertFalse(list.contains(word), word)
        }
        // The release check supplies the original UTF-8 list before removing it from
        // the app bundle. Ordinary test runs need only the packed runtime asset.
        if let path = ProcessInfo.processInfo.environment["HEX_VALID_ORIGINAL"] {
            let text = try String(contentsOfFile: path, encoding: .utf8)
            let words = text.split(separator: "\n").map { String($0.split(separator: "\t")[0]) }
            XCTAssertEqual(words.count, 525_084)
            let started = DispatchTime.now().uptimeNanoseconds
            for word in words {
                guard list.contains(word) else { return XCTFail("missing source word: \(word)") }
                guard !list.contains(word + "#") else { return XCTFail("false member: \(word)#") }
            }
            let micros = Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000
            print("HXVB: \(words.count) positives + \(words.count) negatives, \(micros / Double(words.count * 2)) µs/lookup")
        }
    }

    /// Words people type that NKJP and ParlaMint never write ("postować", "postuje"):
    /// `scripts/add-polish-valid-words.py` adds them, so Polish reads them as words instead
    /// of as new ones (issue #3717).
    func testPolishKeepsEverydayWordsTheCorpusMisses() throws {
        let list = try XCTUnwrap(HexWordList.bundled("pl"))
        for word in ["postować", "postuje", "postuję", "postujesz", "postują"] {
            XCTAssertTrue(list.contains(word), word)
        }
    }

    func testTruncatedAndCorruptBinaryRejectWithoutReadingPastMapping() throws {
        let original = try Data(contentsOf: bundledURL())
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".validb")
        defer { try? FileManager.default.removeItem(at: url) }
        for length in [4, 20, 31, 128, original.count - 1] {
            try original.prefix(length).write(to: url)
            XCTAssertNil(HexWordList(url: url), "truncation \(length)")
        }
        var corrupt = original
        // An offset outside the mapping is checked before dereferencing a page.
        for i in 28..<32 { corrupt[i] = 0xff }
        try corrupt.write(to: url)
        let list = try XCTUnwrap(HexWordList(url: url))
        XCTAssertFalse(list.contains("aalborg"))
    }
}