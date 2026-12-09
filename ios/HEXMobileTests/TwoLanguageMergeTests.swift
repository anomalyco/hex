import CoreMedia
import Foundation
import Speech
import XCTest
@testable import HEX

/// Labs › Two-language dictation's merge: two readings of one recording, the more
/// confident reading for each piece, with a language change costing enough that one doubtful
/// word never flips it, and the primary's own text whenever the second reading adds nothing.
final class TwoLanguageMergeTests: XCTestCase {
    private func word(
        _ text: String,
        _ start: TimeInterval,
        _ end: TimeInterval,
        _ confidence: Double
    ) -> TwoLanguageTimedWord {
        TwoLanguageTimedWord(text: text, start: start, end: end, confidence: confidence)
    }

    func testEquallyOrLessConfidentSecondaryKeepsThePrimaryReading() {
        let primary = [
            word(" hello", 0, 0.5, 0.9),
            word(" world", 0.5, 1.0, 0.9),
        ]
        let equal = [
            word(" hello", 0, 0.5, 0.9),
            word(" world", 0.5, 1.0, 0.9),
        ]
        let quieter = [
            word(" hello", 0, 0.5, 0.5),
            word(" world", 0.5, 1.0, 0.5),
        ]

        for secondary in [equal, quieter] {
            let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
            XCTAssertEqual(merged.text, "hello world")
            XCTAssertEqual(merged.winner, .primary)
            XCTAssertFalse(merged.usedSecondary)
        }
    }

    func testMixedSentenceKeepsTheConfidentReadingPerPiece() {
        // German at the start, English at the end, each read badly by the other language.
        let primary = [
            word(" ich", 0, 0.4, 0.9),
            word(" bin", 0.4, 0.8, 0.9),
            word(" hallo", 0.8, 1.4, 0.2),
            word(" welt", 1.4, 2.0, 0.2),
        ]
        let secondary = [
            word(" each", 0, 0.4, 0.1),
            word(" been", 0.4, 0.8, 0.1),
            word(" hello", 0.8, 1.4, 0.9),
            word(" world", 1.4, 2.0, 0.9),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "ich bin hello world")
        XCTAssertEqual(merged.winner, .secondary)
        XCTAssertTrue(merged.usedSecondary)
    }

    func testLanguageChangeWhereTheReadingsNeverEndAWordTogetherKeepsBothStretches() {
        // English, then Chinese, in one recording (times and confidences as Apple Speech gave
        // them for a Samantha-then-Tingting clip, shortened). The Chinese reading hears the
        // English as one long garbled word that ends after the English does, and the English
        // reading hears the Chinese as garbled words, so the readings never end a word
        // together until the very end.
        let primary = [
            word(" Thanks", 0.0, 0.3, 0.98),
            word(" again", 0.3, 0.6, 1.0),
            word(" for", 0.6, 0.9, 1.0),
            word(" your", 0.9, 1.1, 1.0),
            word(" help", 1.1, 1.4, 1.0),
            word(" last", 1.4, 1.7, 1.0),
            word(" week.", 1.7, 2.3, 0.72),
            word(" Zen", 2.7, 3.2, 0.2),
            word(" wash", 3.2, 3.9, 0.15),
            word(" so", 3.9, 4.6, 0.1),
        ]
        let secondary = [
            word("fromiauthch", 0.0, 2.5, 0.3),
            word("现在", 2.7, 3.0, 0.95),
            word("我", 3.0, 3.25, 0.95),
            word("说", 3.25, 3.45, 0.95),
            word("中文。", 3.45, 4.6, 0.95),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "Thanks again for your help last week. 现在我说中文。")
        XCTAssertTrue(merged.usedSecondary)
    }

    func testSwitchCostKeepsASingleDoubtfulWordInThePrimaryReading() {
        // The middle word is much better in the secondary reading, but two changes cost more
        // than that one word gains.
        let primary = [
            word(" a", 0, 0.3, 0.9),
            word(" b", 0.3, 0.6, 0.4),
            word(" c", 0.6, 0.9, 0.9),
        ]
        let secondary = [
            word(" x", 0, 0.3, 0.3),
            word(" y", 0.3, 0.6, 0.9),
            word(" z", 0.6, 0.9, 0.3),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "a b c")
        XCTAssertEqual(merged.winner, .primary)
        XCTAssertFalse(merged.usedSecondary)
    }

    func testSeamWordReadTwiceIsKeptOnce() {
        // The primary closes its German piece with "Shared" at 0.7-0.9; the secondary starts
        // its English piece with the same spoken word at 0.8-1.0, overlapping by half the
        // shorter one.
        let primary = [
            word(" eins", 0, 0.3, 0.9),
            word(" zwei", 0.3, 0.5, 0.9),
            word(" Shared", 0.7, 0.9, 0.9),
        ]
        let secondary = [
            word(" one", 0, 0.3, 0.1),
            word(" two", 0.3, 0.5, 0.1),
            word(" drei", 0.5, 0.8, 0.1),
            word(" Shared", 0.8, 1.0, 0.9),
            word(" weiter", 1.0, 1.4, 0.9),
            word(" end", 1.4, 1.7, 0.9),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "eins zwei Shared weiter end")
        XCTAssertEqual(merged.winner, .primary)
        XCTAssertTrue(merged.usedSecondary)
    }

    func testSameTextApartInTimeIsKeptTwice() {
        // The same word said twice: the readings' spans do not overlap, so it is not a seam
        // duplicate and both stay.
        let primary = [
            word(" eins", 0, 0.3, 0.9),
            word(" zwei", 0.3, 0.5, 0.9),
            word(" Shared", 0.7, 0.9, 0.9),
        ]
        let secondary = [
            word(" one", 0, 0.3, 0.1),
            word(" two", 0.3, 0.5, 0.1),
            word(" drei", 0.5, 0.9, 0.1),
            word(" Shared", 1.0, 1.2, 0.9),
            word(" end", 1.2, 1.5, 0.9),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "eins zwei Shared Shared end")
        XCTAssertEqual(merged.winner, .primary)
        XCTAssertTrue(merged.usedSecondary)
    }

    func testEmptySecondaryReturnsThePrimaryText() {
        let primary = [
            word(" hello", 0, 0.5, 0.9),
            word(" world", 0.5, 1.0, 0.9),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: [])
        XCTAssertEqual(merged.text, "hello world")
        XCTAssertEqual(merged.winner, .primary)
        XCTAssertFalse(merged.usedSecondary)

        let nothing = TwoLanguageMerger.merge(primary: [], secondary: [])
        XCTAssertEqual(nothing.text, "")
        XCTAssertEqual(nothing.winner, .primary)
        XCTAssertFalse(nothing.usedSecondary)
    }

    func testAllPrimaryUnspacedTextLeavesSecondaryUnused() {
        // Chinese runs arrive without spaces; the merge need not reconstruct them because a
        // primary-only result keeps Apple's own text.
        let primary = [
            word("你好", 0, 0.5, 0.9),
            word("世界", 0.5, 1.0, 0.9),
        ]
        let secondary = [
            word("nǐ hǎo", 0, 0.5, 0.2),
            word("shì jiè", 0.5, 1.0, 0.2),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "你好世界")
        XCTAssertEqual(merged.winner, .primary)
        XCTAssertFalse(merged.usedSecondary)
    }

    func testMixedOutputKeepsTheWinningRunsPunctuation() {
        let primary = [
            word(" hallo", 0, 0.5, 0.9),
            word(" welt", 0.5, 1.0, 0.2),
        ]
        let secondary = [
            word(" hello", 0, 0.5, 0.2),
            word(" world!", 0.5, 1.0, 0.95),
        ]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "hallo world!")
        XCTAssertTrue(merged.usedSecondary)
    }

    func testReadingCoveringLessAudioDoesNotWinOnConfidenceAlone() {
        // The primary is more confident but covers a tenth of the segment; the secondary
        // covers all of it less confidently and so has more confident audio to offer.
        let primary = [word(" hi", 0, 0.1, 0.9)]
        let secondary = [word(" hello there", 0, 1.0, 0.8)]

        let merged = TwoLanguageMerger.merge(primary: primary, secondary: secondary)
        XCTAssertEqual(merged.text, "hello there")
        XCTAssertEqual(merged.winner, .secondary)
        XCTAssertTrue(merged.usedSecondary)
    }

    // Timed words as Apple Speech's `SpeechTranscriber` (macOS 26.7, same options as
    // `AppleSpeechTwoLanguage`) read a German clip (`say -v Anna`, 16 kHz) in de-DE and en-US.
    // en-US hears German as the German-looking pseudo-words people report ("dieschbrach,
    // erke nunges sprockhen"), but far less confidently, so the merge keeps German whichever
    // language is primary: it isn't what turns pure German into gibberish.
    private var germanReadInGerman: [TwoLanguageTimedWord] {
        [
            word("Ich", 0.00, 0.48, 0.998), word(" habe", 0.48, 0.60, 0.998),
            word(" heute", 0.60, 0.84, 0.998), word(" Morgen", 0.84, 1.14, 0.995),
            word(" mit", 1.14, 1.50, 0.999), word(" meinem", 1.50, 1.74, 0.971),
            word(" Kollegen", 1.74, 2.22, 0.999), word(" über", 2.22, 2.52, 0.999),
            word(" die", 2.52, 2.70, 0.997), word(" Spracherkennung", 2.70, 3.66, 0.992),
            word(" gesprochen", 3.66, 4.02, 0.999), word(" und", 4.02, 4.56, 0.997),
            word(" wir", 4.56, 4.80, 0.999), word(" waren", 4.80, 5.04, 0.999),
            word(" uns", 5.04, 5.34, 0.999), word(" einig,", 5.34, 6.06, 1.000),
            word(" dass", 6.06, 6.24, 1.000), word(" die", 6.24, 6.48, 0.999),
            word(" Ergebnisse", 6.48, 6.78, 0.999), word(" überraschend", 6.78, 7.68, 0.999),
            word(" gut", 7.68, 7.86, 0.998), word(" sind.", 7.86, 8.17, 0.999),
        ]
    }

    private var germanReadInEnglish: [TwoLanguageTimedWord] {
        [
            word("Ich", 0.00, 0.30, 0.480), word(" habe", 0.30, 0.54, 0.414),
            word(" haute", 0.54, 0.78, 0.115), word(" mergen", 0.78, 1.26, 0.264),
            word(" mitt", 1.26, 1.44, 0.266), word(" meinem", 1.44, 1.80, 0.334),
            word(" collegen,", 1.80, 2.28, 0.449), word(" über", 2.28, 2.52, 0.553),
            word(" dieschbrach,", 2.52, 3.12, 0.365), word(" erke", 3.12, 3.36, 0.592),
            word(" nunges", 3.36, 3.72, 0.486), word(" sprockhen,", 3.72, 4.32, 0.338),
            word(" und", 4.32, 4.50, 0.713), word(" wier", 4.50, 4.80, 0.608),
            word(" waren", 4.80, 4.98, 0.444), word(" unds", 4.98, 5.40, 0.483),
            word(" einich,", 5.40, 5.94, 0.697), word(" das", 5.94, 6.24, 0.733),
            word(" die", 6.24, 6.36, 0.754), word(" erget", 6.36, 6.78, 0.413),
            word(" neser", 6.78, 7.08, 0.255), word(" lüber", 7.08, 7.32, 0.507),
            word(" rashent", 7.32, 7.68, 0.414), word(" Gutzind.", 7.68, 8.17, 0.550),
        ]
    }

    private let germanSentence = "Ich habe heute Morgen mit meinem Kollegen über die Spracherkennung gesprochen und wir waren uns einig, dass die Ergebnisse überraschend gut sind."

    func testPureGermanStaysGermanWithGermanPrimary() {
        let merged = TwoLanguageMerger.merge(primary: germanReadInGerman, secondary: germanReadInEnglish)
        XCTAssertFalse(merged.usedSecondary)
        XCTAssertEqual(merged.text, germanSentence)
    }

    func testPureGermanStaysGermanWithEnglishPrimary() {
        // An English iPhone on Automatic: en-US is primary, German the second reading.
        let merged = TwoLanguageMerger.merge(primary: germanReadInEnglish, secondary: germanReadInGerman)
        XCTAssertEqual(merged.text, germanSentence)
        XCTAssertEqual(merged.winner, .secondary)
    }

    @available(iOS 26.0, *)
    func testTheWinningReadingsLanguageIsWhatThePipelineRunsIn() {
        let pair = AppleSpeechTwoLanguage.Pair(primary: Locale(identifier: "en-US"), secondary: Locale(identifier: "de-DE"))
        let merged = TwoLanguageMerger.merge(primary: germanReadInEnglish, secondary: germanReadInGerman)
        XCTAssertEqual(pair.language(of: merged.winner).identifier(.bcp47), "de-DE")
        // English's filler rules over German text drop "Er" and "um": why it matters.
        XCTAssertEqual(
            TranscriptFormatter.format("Er kommt um acht.", style: .polished, language: "en-US"),
            "Kommt acht."
        )
        XCTAssertEqual(
            TranscriptFormatter.format("Er kommt um acht.", style: .polished, language: "de-DE"),
            "Er kommt um acht."
        )
    }

    @available(iOS 26.0, *)
    func testSecondLanguageFallsBackToThePreferredLanguages() {
        // Hex's keyboard on Automatic lists no language: the iPhone's next one is read.
        XCTAssertEqual(
            AppleSpeechTwoLanguage.secondaryCandidates(keyboard: [], preferred: ["en-US", "de-DE"], primaryCode: "en"),
            ["de-DE"]
        )
        // The keyboard's languages first, each language once, never the primary's.
        XCTAssertEqual(
            AppleSpeechTwoLanguage.secondaryCandidates(
                keyboard: ["en-GB", "fr-FR"],
                preferred: ["en-US", "de-DE", "fr-CA"],
                primaryCode: "en"
            ),
            ["fr-FR", "de-DE"]
        )
        XCTAssertEqual(
            AppleSpeechTwoLanguage.secondaryCandidates(keyboard: [], preferred: ["en-US"], primaryCode: "en"),
            []
        )
    }

    func testShortEnglishClauseInsideGermanIsLost() {
        // German, an English clause (`say -v Samantha`), German again, read as Apple Speech
        // read it. Each reading glues the other language into long confident words ("weil" +
        // "deployment" -> "weilloyment" at 0.85; "The" stretched over 1.3 s of German), so no
        // cut separates the clause, and the German reading's guesses win: the "funny words
        // that remotely look German" of mixed speech. Two monolingual readings can't fix
        // this by tuning; Multilingual (Parakeet Ultra) hears mixed speech in one pass.
        let german = [
            word("Ich", 0.00, 0.48, 0.837), word(" habe", 0.48, 0.60, 0.900),
            word(" das", 0.60, 0.84, 0.872), word(" Meeting", 0.84, 1.26, 0.886),
            word(" verschoben,", 1.26, 2.04, 0.862), word(" weilloyment", 2.04, 3.18, 0.848),
            word(" p", 3.18, 3.36, 0.450), word(" still", 3.36, 4.08, 0.790),
            word(" broken.", 4.08, 4.74, 0.759), word(" Aber", 4.74, 4.92, 0.575),
            word(" morgen", 4.92, 5.22, 0.965), word(" sollte", 5.22, 5.58, 0.995),
            word(" es", 5.58, 5.82, 0.991), word(" wieder", 5.82, 6.12, 0.622),
            word(" funktionieren.", 6.12, 7.04, 0.943),
        ]
        let english = [
            word("The", 1.32, 2.58, 0.408), word(" deployment", 2.58, 3.06, 0.979),
            word(" pipeline", 3.06, 3.60, 0.976), word(" is", 3.60, 3.90, 0.975),
            word(" still", 3.90, 4.02, 0.983), word(" broken.", 4.02, 4.38, 0.734),
            word(" Aber", 4.44, 4.86, 0.494), word(" Morgenzolte", 4.86, 5.64, 0.375),
            word(" is", 5.64, 5.76, 0.423), word(" Wieder", 5.76, 6.18, 0.125),
            word(" Funktioniren.", 6.18, 7.04, 0.250),
        ]

        let merged = TwoLanguageMerger.merge(primary: german, secondary: english)
        XCTAssertEqual(
            merged.text,
            "Ich habe das Meeting verschoben, weilloyment p still broken. Aber morgen sollte es wieder funktionieren."
        )
        XCTExpectFailure("Known limit of merging two monolingual readings: the English clause is lost") {
            XCTAssertTrue(merged.text.contains("deployment pipeline"))
        }
    }

    @available(iOS 26.0, *)
    func testWordsKeepRunsSpacingAndAttachPunctuation() {
        var text = AttributedString("“")
        text += timed(" Hello", 0, 0.5, 0.9)
        text += timed(" world", 0.5, 1.0, 0.8)
        text += timed(".", 0.95, 1.05, 0.3)
        text += AttributedString("!")
        text += timed(" again", 1.0, 1.5, 0.7)

        let words = AppleSpeechTwoLanguage.words(in: text)
        XCTAssertEqual(words.count, 3)
        XCTAssertEqual(words.map(\.text), ["“ Hello", " world.!", " again"])
        XCTAssertEqual(words[0].start, 0, accuracy: 0.0001)
        XCTAssertEqual(words[1].end, 1.05, accuracy: 0.0001)
        XCTAssertEqual(words[1].confidence, 0.8, accuracy: 0.0001)
        XCTAssertEqual(words[2].start, 1.0, accuracy: 0.0001)
    }

    @available(iOS 26.0, *)
    private func timed(
        _ text: String,
        _ start: Double,
        _ end: Double,
        _ confidence: Double
    ) -> AttributedString {
        var attributes = AttributeContainer()
        attributes[AttributeScopes.SpeechAttributes.TimeRangeAttribute.self] = CMTimeRange(
            start: CMTime(seconds: start, preferredTimescale: 600),
            duration: CMTime(seconds: end - start, preferredTimescale: 600)
        )
        attributes[AttributeScopes.SpeechAttributes.ConfidenceAttribute.self] = confidence
        var piece = AttributedString(text)
        piece.mergeAttributes(attributes)
        return piece
    }
}
