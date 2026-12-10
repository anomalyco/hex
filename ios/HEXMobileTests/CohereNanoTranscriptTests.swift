import XCTest
@testable import HEX

/// Cohere Transcribe 2 Nano's raw transcript text (issue #3716): a whole dictation the model
/// wrapped in quotation marks loses them, while quotes the person typed or partly quoted stay.
final class CohereNanoTranscriptTests: XCTestCase {
    func testAWrappedDictationLosesTheModelQuotes() {
        XCTAssertEqual(CohereNanoFrontend.unwrapped("\"Jutro rano jadę do Gdyni.\""), "Jutro rano jadę do Gdyni.")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("\u{201C}Jutro rano jadę do Gdyni.\u{201D}"), "Jutro rano jadę do Gdyni.")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("  \"Jutro idę do sklepu\"  "), "Jutro idę do sklepu")
    }

    func testQuotesThePersonMeantStay() {
        // Half a pair, quotes only part of the way in, two pairs, nothing inside.
        XCTAssertEqual(CohereNanoFrontend.unwrapped("\"Jutro idę"), "\"Jutro idę")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("Powiedział \"jutro\" i wyszedł"), "Powiedział \"jutro\" i wyszedł")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("\"\u{201C}a\u{201D}\""), "\u{201C}a\u{201D}")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("\"\""), "\"\"")
        XCTAssertEqual(CohereNanoFrontend.unwrapped("Jutro idę do sklepu."), "Jutro idę do sklepu.")
    }

    func testAWrappedChunkKeepsItsNeighbourUnwrapped() {
        let chunks = ["\"Jutro rano jadę do Gdyni.\"", "Wrócę wieczorem."].map(CohereNanoFrontend.unwrapped)
        XCTAssertEqual(CohereNanoFrontend.joinTranscripts(chunks), "Jutro rano jadę do Gdyni. Wrócę wieczorem.")
    }
}
