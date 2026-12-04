import XCTest
@testable import HEX

/// Deterministic shared pipeline rules (`DictationPipeline.run`) and `CleanupReconstruction`
/// (`SpokenCleanupRules` in Spanish, German, and Norwegian), verified without any Core ML
/// model bundled in `HEXKeyboard.appex`.
final class CleanupTaggerTests: XCTestCase {
    private struct ReconstructFixture: Decodable {
        struct Case: Decodable {
            let words: [String]
            let labels: [Int]
            let output: String
        }

        let cases: [Case]
    }

    // MARK: Reconstruction (`SpokenCleanupRules`)

    func testReconstructionMatchesTheJavaScriptReference() throws {
        let url = try XCTUnwrap(
            Bundle(for: CleanupTaggerTests.self).url(forResource: "cleanup-reconstruct", withExtension: "json")
        )
        let fixture = try JSONDecoder().decode(ReconstructFixture.self, from: Data(contentsOf: url))
        var failures: [String] = []
        for item in fixture.cases {
            let output = CleanupReconstruction.reconstruct(item.words, deletes: item.labels.map { $0 == 1 })
            if output != item.output {
                failures.append("\(item.words) \(item.labels): \(output) != \(item.output)")
            }
        }
        XCTAssertEqual(failures, [], "\(failures.count) of \(fixture.cases.count) cases")
    }

    func testReconstructionRepairsPunctuationAndCapitals() {
        func rebuild(_ text: String, _ deletes: [Int]) -> String {
            CleanupReconstruction.reconstruct(
                text.split(separator: " ").map(String.init),
                deletes: deletes.map { $0 == 1 }
            )
        }
        XCTAssertEqual(
            rebuild("Hey Tim, um, are you available on Friday at 3pm, actually 4pm?", [0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 0]),
            "Hey Tim, are you available on Friday at 4pm?"
        )
        XCTAssertEqual(rebuild("Can you, um, send it", [0, 0, 1, 0, 0]), "Can you send it")
        XCTAssertEqual(rebuild("Thanks, um. See you", [0, 1, 0, 0]), "Thanks. See you")
        XCTAssertEqual(rebuild("Um, so we go", [1, 0, 0, 0]), "So we go")
        XCTAssertEqual(rebuild("We left... um, early", [0, 0, 1, 0]), "We left early")
        XCTAssertEqual(rebuild("Call me at 5, um,", [0, 0, 0, 0, 1]), "Call me at 5")
        XCTAssertEqual(rebuild("See you, uh.", [0, 0, 1]), "See you.")
        XCTAssertEqual(rebuild("Um, 😀ok", [1, 0]), "😀ok")
        XCTAssertEqual(rebuild("Um, ßtraße", [1, 0]), "SStraße")
        XCTAssertEqual(rebuild("Um, iPhone", [1, 0]), "iPhone")
        XCTAssertEqual(rebuild("um uh", [1, 1]), "")
    }

    // MARK: Hoisted Deterministic Pipeline Rules

    func testKeyboardBundleContainsNoCoreMLCleanupModel() throws {
        let plugins = try XCTUnwrap(Bundle.main.builtInPlugInsURL)
        let keyboard = plugins.appendingPathComponent("HEXKeyboard.appex", isDirectory: true)
        if FileManager.default.fileExists(atPath: keyboard.path) {
            let contents = try FileManager.default.contentsOfDirectory(atPath: keyboard.path)
            XCTAssertFalse(
                contents.contains(where: { $0.contains("CleanupTagger") }),
                "HEXKeyboard.appex must not bundle any CleanupTagger model or vocabulary: \(contents)"
            )
        }
    }

    func testSpokenAtSignsApplyWithCleanupOffButNotInVerbatim() async {
        let spoken = "Mail it to john at the rate gmail dot com."
        for style in [DictationStyle.polished, .casual, .notes] {
            let stages = await DictationPipeline(
                style: style,
                language: "en-IN",
                cleanupTagger: false
            ).run(spoken)
            XCTAssertEqual(stages.tagged, "Mail it to john@gmail.com.", "\(style)")
        }
        let verbatim = await DictationPipeline(
            style: .verbatim,
            language: "en-IN",
            cleanupTagger: false
        ).run(spoken)
        XCTAssertEqual(verbatim.tagged, spoken)

        let spanish = await DictationPipeline(
            style: .polished,
            language: "es-ES",
            cleanupTagger: false
        ).run(spoken)
        XCTAssertEqual(spanish.tagged, spoken)
    }

    func testOtherLanguagesGetDeterministicRulesAndNeverInvokeEnglishCleanupOverride() async {
        for (language, spoken, cleaned) in [
            ("nb-NO", "Vi sender den tirsdag, nei vent, torsdag.", "Vi sender den torsdag."),
            ("es-MX", "Te digo que no puedo ir.", "Te digo que no puedo ir."),
            ("es-ES", "Nos vemos a las 3, digo, a las 4.", "Nos vemos a las 4."),
            ("de-DE", "Wir treffen uns um 3, nein, um 4.", "Wir treffen uns um 4."),
            ("fr-FR", "On se voit mardi, non, jeudi.", "On se voit mardi, non, jeudi."),
        ] {
            let stages = await DictationPipeline(
                style: .polished,
                language: language,
                cleanupTagger: true
            ).run(spoken, cleanupOverride: { _ in
                XCTFail("English cleanupOverride must never run for \(language)")
                return nil
            })
            XCTAssertEqual(stages.tagged, cleaned, language)

            let offStages = await DictationPipeline(
                style: .polished,
                language: language,
                cleanupTagger: false
            ).run(spoken)
            XCTAssertEqual(offStages.tagged, spoken, "\(language) cleanup off")

            let verbatim = await DictationPipeline(
                style: .verbatim,
                language: language,
                cleanupTagger: true
            ).run(spoken)
            XCTAssertEqual(verbatim.tagged, spoken, "\(language) Verbatim")
        }
    }

    func testCountsKeepEveryNumberFromEverySpeechModel() async {
        for enabled in [true, false] {
            for (heard, cleaned) in [
                ("Test one, 2, 3.", "Test 1, 2, 3."),
                ("Test one two three.", "Test 1, 2, 3."),
                ("Test, one, two, three.", "Test, 1, 2, 3."),
                ("Test 123", "Test 1, 2, 3"),
                ("Test 1, 2, 3", "Test 1, 2, 3"),
                ("Testing 123", "Testing 1, 2, 3"),
                ("Counting one, two, three, four.", "Counting 1, 2, 3, 4."),
                ("One, two, three, testing.", "1, 2, 3, testing."),
                ("1, 2, 3, testing", "1, 2, 3, testing"),
            ] {
                let stages = await DictationPipeline(
                    style: .polished,
                    language: "en-US",
                    cleanupTagger: enabled
                ).run(heard)
                XCTAssertEqual(stages.tagged, cleaned, "\(heard), cleanup \(enabled)")
            }
        }
        let verbatim = await DictationPipeline(
            style: .verbatim,
            language: "en-US",
            cleanupTagger: true
        ).run("Test one, 2, 3.")
        XCTAssertEqual(verbatim.tagged, "Test one, 2, 3.")
    }
}