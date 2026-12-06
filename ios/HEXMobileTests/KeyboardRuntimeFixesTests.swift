import AVFAudio
import UIKit
import XCTest
@testable import HEX

@MainActor
final class KeyboardRuntimeFixesTests: XCTestCase {
    // MARK: - Shared UserDefaults & Batched Layout Rebuilds

    func testSharedAppGroupDefaultsReturnsSingleCachedInstance() {
        let first = KeyboardBridge.defaults(suiteName: KeyboardBridge.appGroup)
        let second = KeyboardBridge.defaults(suiteName: KeyboardBridge.appGroup)
        if let first, let second {
            XCTAssertTrue(first === second, "production App Group lookups reuse one cached UserDefaults instance")
        }
    }

    func testEngineBatchUpdatesCoalesceMultipleGeometryChangesIntoOneLayoutRebuild() {
        let target = FixtureTextTarget(text: "")
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target)
        let startRevision = engine.layoutRevision

        engine.performBatchUpdates {
            engine.orientation = .landscape
            engine.horizontalInset = 44
            engine.width = 812
            engine.availableHeight = 198
            engine.showsNumberRow = true
        }

        XCTAssertEqual(
            engine.layoutRevision,
            startRevision + 1,
            "five layout-affecting mutations inside performBatchUpdates rebuild KeyboardLayout once"
        )
        XCTAssertEqual(engine.layout.width, 812)
    }

    // MARK: - Labs › Smart context autocorrect: the typing model in the keyboard's memory

    func testTypingModelBudgetCountsAFirstLoadByHowItsWeightsAreStored() {
        let mb = TypingLMBudget.megabyte
        // The simulator sets no limit: it may always load.
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 40 * mb, available: 0, firstLoad: true, quantization: "int8_pc"))
        // An iPhone 17 Pro's keyboard (177 MB) just opened: 16-bit weights fit a first load
        // with room to spare, 8-bit ones (129 MB measured) only just, and not once the
        // keyboard has dictated (56 MB) or on a 6 GB iPhone's 131 MB; once Core ML has
        // compiled them here, they load anywhere the 16-bit ones do.
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 144 * mb, firstLoad: true, quantization: "fp16"))
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 144 * mb, firstLoad: true, quantization: "int8_pc"))
        XCTAssertFalse(TypingLMBudget.allowsLoad(footprint: 56 * mb, available: 121 * mb, firstLoad: true, quantization: "int8_pc"))
        XCTAssertFalse(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 98 * mb, firstLoad: true, quantization: "int8_pc"))
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 98 * mb, firstLoad: true, quantization: "fp16"))
        XCTAssertFalse(
            TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 144 * mb, firstLoad: true, quantization: nil),
            "an unknown packing counts as worse than either"
        )
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 56 * mb, available: 121 * mb, firstLoad: false, quantization: "int8_pc"))
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 98 * mb, firstLoad: false, quantization: "int8_pc"))
        // With the speech model loaded and little left, not even a later load.
        XCTAssertFalse(TypingLMBudget.allowsLoad(footprint: 140 * mb, available: 37 * mb, firstLoad: false, quantization: "fp16"))
        // Under the speech model's own floor, never.
        XCTAssertFalse(TypingLMBudget.allowsLoad(footprint: 30 * mb, available: 90 * mb, firstLoad: false, quantization: "fp16"))
        XCTAssertTrue(TypingLMBudget.allowsStaying(available: 0))
        XCTAssertTrue(TypingLMBudget.allowsStaying(available: 30 * mb))
        XCTAssertFalse(TypingLMBudget.allowsStaying(available: 10 * mb))
        // Only a tight keyboard gives the model up for dictation.
        XCTAssertTrue(TypingLMBudget.yieldsForDictation(footprint: 60 * mb, available: 71 * mb))
        XCTAssertFalse(TypingLMBudget.yieldsForDictation(footprint: 60 * mb, available: 117 * mb))
        XCTAssertFalse(TypingLMBudget.yieldsForDictation(footprint: 60 * mb, available: 0))
        // 6 GB iPhones report about 5.5 GB; 4 GB ones keep the typing models they have.
        XCTAssertTrue(TypingLMHardwareGate.isEligible(physicalMemory: 5_900_000_000))
        XCTAssertFalse(TypingLMHardwareGate.isEligible(physicalMemory: 3_900_000_000))
    }

    func testTypingModelLoadsNothingItShouldNotAndStaysSetAsideAfterAFailure() throws {
        let suite = "KeyboardRuntimeFixesTests-typing-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        final class World: @unchecked Sendable {
            var installed: TypingLMModelStore.Installed?
            var memory = KeyboardNeuralLM.Memory(footprint: 0, available: 0, neural: 0)
            var now = Date(timeIntervalSince1970: 1_000_000)
            var located = 0
        }
        let world = World()
        let model = KeyboardNeuralLM(
            execution: .immediate,
            locate: {
                world.located += 1
                return world.installed
            },
            memory: { world.memory },
            shared: defaults, local: defaults, requiresNeuralEngine: false,
            now: { world.now }
        )
        XCTAssertEqual(model.status, .unloaded)
        XCTAssertNil(model.snapshot(leftContext: "how can we fix "))

        // Nothing installed: nothing loads, and the next try looks again.
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.notInstalled))
        model.warmUp()
        XCTAssertEqual(world.located, 2)
        model.prefetchBoundary(leftContext: "how can we fix ")
        XCTAssertNil(model.snapshot(leftContext: "how can we fix "))

        // A memory warning: nothing loads for five minutes, in this process.
        model.handleMemoryWarning()
        XCTAssertEqual(model.status, .unavailable(.memoryWarning))
        world.now += 299
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.memoryWarning))
        XCTAssertEqual(world.located, 2, "not even looked for")
        world.now += 2
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.notInstalled))
        // A view controller iOS warned stays out for good.
        model.warmUp(memoryWarned: true)
        XCTAssertEqual(model.status, .unavailable(.memoryWarning))
        world.now += 301

        // Too little room for a first load of 8-bit weights (a keyboard that has dictated); the
        // next try measures again.
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("typing-lm-\(UUID().uuidString)", isDirectory: true)
        world.installed = TypingLMModelStore.Installed(
            directory: folder, model: folder.appendingPathComponent("HexTypingLM.0123.mlmodelc"),
            tokenizer: folder.appendingPathComponent("tokenizer.hxtk"), quantization: "int8_pc"
        )
        let mb = TypingLMBudget.megabyte
        world.memory = .init(footprint: 56 * mb, available: 121 * mb, neural: 0)
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.shortOfMemory))

        // A keyboard that ended while loading this very model left its note: not tried again
        // for a week.
        world.memory = .init(footprint: 0, available: 0, neural: 0)
        defaults.set("HexTypingLM.0123.mlmodelc|\(world.now.timeIntervalSince1970 - 60)", forKey: KeyboardNeuralLM.loadingKey)
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.loadInterrupted))
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.loadInterrupted), "set aside in this process")
        model.unload()
        XCTAssertEqual(model.status, .unloaded, "the switch turned off and on tries again")
        defaults.set("HexTypingLM.0123.mlmodelc|\(world.now.timeIntervalSince1970 - 6 * 86_400)", forKey: KeyboardNeuralLM.loadingKey)
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.loadInterrupted), "six days on, still")
        model.unload()
        defaults.set("HexTypingLM.0123.mlmodelc|\(world.now.timeIntervalSince1970 - 8 * 86_400)", forKey: KeyboardNeuralLM.loadingKey)

        // The files aren't there: the load fails, clears its note, and is not tried again.
        let looked = world.located
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.loadFailed))
        XCTAssertNil(defaults.string(forKey: KeyboardNeuralLM.loadingKey))
        model.warmUp()
        XCTAssertEqual(world.located, looked + 1, "a failed load is not retried in this process")
        model.yieldForDictation()
        model.resumeAfterDictation()
        XCTAssertEqual(model.status, .unavailable(.loadFailed))
    }
    /// The real model against the scores its exporter wrote beside it (`reference.json`, from
    /// the unquantized weights): loading, a boundary's odds, a whole clause's, and what it
    /// lets go of. Opt-in: `HEX_TYPING_LM_DIR` names the model's folder.
    func testTypingModelAnswersAsItsReferenceAndLetsGoUnderMemoryPressure() throws {
        guard let path = ProcessInfo.processInfo.environment["HEX_TYPING_LM_DIR"], !path.isEmpty else {
            throw XCTSkip("set HEX_TYPING_LM_DIR to a folder with the compiled model, tokenizer.json and reference.json")
        }
        struct Reference: Decodable {
            struct Next: Decodable {
                struct Candidate: Decodable { let word: String; let exact: Double? }
                let left: String
                let candidates: [Candidate]
            }
            struct Clause: Decodable {
                struct Score: Decodable { let word: String; let total: Double }
                let left: String
                let right: String
                let scores: [Score]
            }
            let next: [Next]
            let clauses: [Clause]
        }
        let directory = URL(fileURLWithPath: path, isDirectory: true)
        let installed = try XCTUnwrap(TypingLMModelStore.installed(in: directory, requiresMarker: false))
        let reference = try JSONDecoder().decode(Reference.self, from: Data(contentsOf: directory.appendingPathComponent("reference.json")))
        let suite = "KeyboardRuntimeFixesTests-typing-real-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        final class World: @unchecked Sendable {
            var memory = KeyboardNeuralLM.Memory(footprint: 0, available: 0, neural: 0)
            var now = Date()
        }
        let world = World()
        let model = KeyboardNeuralLM(
            execution: .immediate, locate: { installed }, memory: { world.memory },
            shared: defaults, local: defaults, requiresNeuralEngine: false, now: { world.now }
        )
        let loadStarted = CACurrentMediaTime()
        model.warmUp()
        XCTAssertEqual(model.status, .ready)
        let loadSeconds = CACurrentMediaTime() - loadStarted
        XCTAssertNil(defaults.string(forKey: KeyboardNeuralLM.loadingKey), "the loading note is cleared once it loaded")
        XCTAssertEqual(defaults.string(forKey: KeyboardNeuralLM.loadedKey), installed.model.lastPathComponent)

        // A boundary's odds: within the quantized weights' error of the reference for a word
        // of one token (a capital's share may add to it), nothing for a word of several.
        var checked = 0
        var worst = 0.0
        for item in reference.next {
            model.prefetchBoundary(leftContext: item.left + " ")
            let odds = try XCTUnwrap(model.snapshot(leftContext: item.left + " "), item.left)
            XCTAssertNil(model.snapshot(leftContext: item.left + " and "), "only for exactly the text asked about")
            for candidate in item.candidates {
                guard let exact = candidate.exact else { continue }
                let got = try XCTUnwrap(odds.logProb(of: candidate.word), candidate.word)
                XCTAssertGreaterThanOrEqual(got, exact - 0.75, "\(item.left) | \(candidate.word)")
                if candidate.word == candidate.word.lowercased(), exact > -10 {
                    XCTAssertLessThanOrEqual(got, exact + 1.0, "\(item.left) | \(candidate.word)")
                }
                worst = max(worst, abs(got - exact))
                checked += 1
            }
        }
        XCTAssertGreaterThan(checked, 30)
        model.prefetchBoundary(leftContext: "I think ")
        let think = try XCTUnwrap(model.snapshot(leftContext: "I think "))
        XCTAssertNil(think.logProb(of: "we're"), "a word of several tokens has no single lookup")
        let fix = try XCTUnwrap(reference.next.first { $0.left == "how can we fix" })
        model.prefetchBoundary(leftContext: fix.left + " ")
        let fixOdds = try XCTUnwrap(model.snapshot(leftContext: fix.left + " "))
        XCTAssertGreaterThan(try XCTUnwrap(fixOdds.logProb(of: "this")) - XCTUnwrap(fixOdds.logProb(of: "thus")), 8)

        // The first word of a text or a line is never asked about.
        model.prefetchBoundary(leftContext: "")
        XCTAssertNil(model.snapshot(leftContext: ""))
        XCTAssertNil(model.snapshot(leftContext: fix.left + " "), "an empty context drops what was held")
        model.prefetchBoundary(leftContext: "one line\n")
        XCTAssertNil(model.snapshot(leftContext: "one line\n"))

        // A whole clause, every token counted, in one prediction a candidate.
        var clauseWorst = 0.0
        for item in reference.clauses {
            let answered = expectation(description: item.left)
            model.scoreClause(left: item.left.isEmpty ? "" : item.left + " ", candidates: item.scores.map(\.word), right: item.right) { scores in
                let scores = scores ?? [:]
                for score in item.scores {
                    guard let got = scores[score.word] else {
                        XCTFail("no score for \(score.word) after \(item.left)")
                        continue
                    }
                    XCTAssertEqual(got, score.total, accuracy: 1.25, "\(item.left) | \(score.word) | \(item.right)")
                    clauseWorst = max(clauseWorst, abs(got - score.total))
                }
                if item.scores.count == 2, abs(item.scores[0].total - item.scores[1].total) >= 2,
                   let a = scores[item.scores[0].word], let b = scores[item.scores[1].word] {
                    XCTAssertEqual(a < b, item.scores[0].total < item.scores[1].total, "\(item.left) orders its two words as the reference")
                }
                answered.fulfill()
            }
            wait(for: [answered], timeout: 5)
        }

        // How long a boundary takes here (the simulator runs it on the CPU).
        let contexts = (0..<20).map { "we should meet at \($0) and then go " }
        let prefetchStarted = CACurrentMediaTime()
        for context in contexts { model.prefetchBoundary(leftContext: context) }
        let prefetchMs = (CACurrentMediaTime() - prefetchStarted) * 1000 / Double(contexts.count)
        XCTAssertNotNil(model.snapshot(leftContext: contexts[19]))
        print(String(
            format: "HEX-TYPING-LM load=%.2fs boundary=%.2fms odds_checked=%d worst=%.2f clause_worst=%.2f",
            loadSeconds, prefetchMs, checked, worst, clauseWorst
        ))

        // A memory warning: the model and its answers go, and nothing loads for five minutes.
        model.handleMemoryWarning()
        XCTAssertEqual(model.status, .unavailable(.memoryWarning))
        XCTAssertNil(model.snapshot(leftContext: contexts[19]))
        model.warmUp()
        XCTAssertEqual(model.status, .unavailable(.memoryWarning))
        world.now += TypingLMBudget.reloadAfterWarning + 1
        model.warmUp()
        XCTAssertEqual(model.status, .ready)
        model.prefetchBoundary(leftContext: fix.left + " ")
        XCTAssertNotNil(model.snapshot(leftContext: fix.left + " "))

        // Dictation on a keyboard with room keeps it; a tight one sets it aside until it ends.
        let mb = TypingLMBudget.megabyte
        world.memory = .init(footprint: 60 * mb, available: 117 * mb, neural: 0)
        model.yieldForDictation()
        XCTAssertEqual(model.status, .ready)
        world.memory = .init(footprint: 60 * mb, available: 71 * mb, neural: 0)
        model.yieldForDictation()
        XCTAssertEqual(model.status, .yielded)
        XCTAssertNil(model.snapshot(leftContext: fix.left + " "))
        model.warmUp()
        XCTAssertEqual(model.status, .yielded, "only the dictation's end brings it back")
        world.memory = .init(footprint: 0, available: 0, neural: 0)
        model.resumeAfterDictation()
        XCTAssertEqual(model.status, .ready)
        // Turned off: everything goes.
        model.unload()
        XCTAssertEqual(model.status, .unloaded)
        XCTAssertNil(model.snapshot(leftContext: fix.left + " "))
    }
    // MARK: - LiveFieldTyping Truncated Context Window & Multi-Scalar UTF-16 Deletion

    func testLiveFieldTypingTakesBackLongParagraphWhenHostTruncatesContextBeforeInput() throws {
        let field = WindowedTextTarget(text: "Intro: ", windowLimit: 60)
        let typing = try XCTUnwrap(LiveFieldTyping(target: field))
        let longSpeech = (1...25).map { "sentence\($0)" }.joined(separator: " ")

        typing.show(longSpeech)
        XCTAssertGreaterThan(typing.typed.count, 60)
        XCTAssertEqual(field.documentContextBeforeInput?.count, 60)

        XCTAssertTrue(
            typing.takeBack(),
            "takeBack() must remove all live-typed text even when the host clips documentContextBeforeInput"
        )
        XCTAssertEqual(field.fullText, "Intro: ")

        // Same guarantee when a hidden keyboard leaves >60 chars for the next keyboard to resume.
        field.insertText(longSpeech)
        let resumed = try XCTUnwrap(LiveFieldTyping(resuming: longSpeech, in: field))
        XCTAssertTrue(resumed.takeBack())
        XCTAssertEqual(field.fullText, "Intro: ")
    }

    func testLiveFieldTypingDeletesMultiScalarEmojiOnUTF16UnitProxyWithoutOrphanScalars() throws {
        let field = UTF16UnitDeletingTarget(text: "Status:")
        let typing = try XCTUnwrap(LiveFieldTyping(target: field))

        typing.show("Ship it 👍🏽🇺🇸")
        XCTAssertEqual(field.fullText, "Status: Ship it 👍🏽🇺🇸")

        typing.show("Shipped!")
        XCTAssertEqual(field.fullText, "Status: Shipped!")

        XCTAssertTrue(typing.takeBack())
        XCTAssertEqual(field.fullText, "Status:")
    }

    // MARK: - CleanupV3 Newline & Paragraph Preservation

    func testCleanupTaggerPreservesNewlinesAndParagraphBreaks() async throws {
        let configJSON = """
        {
          "schema_version": 3,
          "max_seq_len": 512,
          "expected_folded_matmuls": 45,
          "prefix_tokens": true,
          "action_crf": {
            "start": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
            "end": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
            "trans": [
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
            ]
          },
          "punct_pair": {
            "weight": [
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,40,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
            ],
            "bias": [20,0,0,0,0,0,0,0,0]
          },
          "schema": {
            "heads": {
              "action": ["KEEP","B_OPENER","I_OPENER","S_FILLER","B_FILLER","I_FILLER","E_FILLER","S_RESTART","B_RESTART","I_RESTART","E_RESTART","B_REPARANDUM","I_REPARANDUM","B_CUE","I_CUE"],
              "punct_edit": ["KEEP_RAW","STRIP_PUNCT","SET_COMMA","SET_PERIOD","SET_QUESTION","SET_EXCLAMATION","SET_COLON","SET_NEWLINE","SET_BULLET"],
              "case_edit": ["KEEP_RAW","CAP_FIRST","LOWER_FIRST","ALL_CAPS"],
              "span": ["O","B_NUMBER","I_NUMBER","B_EMAIL","I_EMAIL","B_URL","I_URL","B_CODE","I_CODE","B_UNIT","I_UNIT"]
            }
          }
        }
        """
        let config = try CleanupV3Config.parse(configJSON)
        let engine = CleanupV3Engine(scorer: { words, _, _ in
            let logits = words.map { word -> CleanupV3Logits in
                var l = CleanupV3Logits()
                let norm = CleanupV3ITN.norm(word)
                l.action[norm == "um" || norm == "uh" ? 3 : 0] = 20
                l.casing[0] = 20
                l.span[0] = 20
                return l
            }
            return (logits, config)
        })

        let input = "First line, um, here.\n\n  \nSecond line, uh, there."
        let rawCleaned = await engine.clean(input)
        let cleaned = try XCTUnwrap(rawCleaned)
        XCTAssertTrue(cleaned.contains("\n\n  \n"), "paragraph and blank-line whitespace preserved: \(cleaned.debugDescription)")
        XCTAssertEqual(
            cleaned.components(separatedBy: "\n"),
            ["First line here.", "", "  ", "Second line there."]
        )
    }

    // MARK: - Bluetooth High-Quality Fallback & Route Switching

    func testBluetoothHighQualityRecordingFallsBackWhenSetCategoryThrowsAndReappliesOnAirPodsSwitch() throws {
        guard #available(iOS 26.0, *) else { return }

        let iPhone = Microphone(uid: "built-in", name: "iPhone Microphone", port: .builtInMic)
        let carKit = Microphone(uid: "car-hfp", name: "Car Hands-Free", port: .bluetoothHFP)
        let airPods = Microphone(uid: "airpods-pro", name: "AirPods Pro", port: .bluetoothHFP)

        // 1. A session that throws when `.bluetoothHighQualityRecording` is passed falls back
        //    cleanly to `.measurement` + `.allowBluetoothHFP` without suppressing alerts.
        let throwingSession = ThrowingHQAudioSession(connected: [iPhone, carKit], throwsOnHQ: true)
        let throwingAudio = SystemAudioManager(session: throwingSession)
        try throwingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(throwingSession.mode, .measurement)
        XCTAssertTrue(throwingSession.categoryOptions.contains(.allowBluetoothHFP))
        XCTAssertFalse(throwingSession.categoryOptions.contains(.bluetoothHighQualityRecording))
        XCTAssertFalse(throwingSession.prefersNoInterruptionsFromSystemAlerts)

        let callsAfterFirst = throwingSession.setCategoryCount
        try throwingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(throwingSession.setCategoryCount, callsAfterFirst, "settled fallback does not repeat setCategory on same device")

        // 2. Switching from a non-HQ car kit to AirPods re-applies `.bluetoothHighQualityRecording`.
        let switchingSession = ThrowingHQAudioSession(connected: [iPhone, carKit], throwsOnHQ: false)
        switchingSession.stripsHQOption = true
        let switchingAudio = SystemAudioManager(session: switchingSession)
        try switchingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertFalse(switchingSession.categoryOptions.contains(.bluetoothHighQualityRecording))

        switchingSession.connected = [iPhone, airPods]
        switchingSession.stripsHQOption = false
        try switchingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(switchingSession.mode, .default)
        XCTAssertTrue(
            switchingSession.categoryOptions.contains(.bluetoothHighQualityRecording),
            "switching Bluetooth input UID from car kit to AirPods re-enables high-quality recording"
        )
        XCTAssertTrue(switchingSession.prefersNoInterruptionsFromSystemAlerts)
    }

    // MARK: - DictationController .opening Snapshot & Queued Handoff Resume

    func testOpeningKeyboardJobPublishesStartingHeartbeatAndResumesHandoffAfterInFlightJob() async throws {
        let suite = "hex.tests.runtime.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        var now: TimeInterval = 1_700_000_000
        let bridge = KeyboardBridge(defaults: defaults)
        let audio = GatedPermissionAudioManager()
        let transcriber = QuickStubTranscriber()
        let controller = DictationController(
            audio: audio,
            keyboardBridge: bridge,
            transcriber: transcriber,
            transcriberFactory: { transcriber },
            now: { now },
            autoPrepareOnInit: false
        )
        controller.prepareModel()
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(controller.phase, .ready)

        // Start a keyboard recording while permission is awaiting: snapshot must be `.starting` with live heartbeat.
        audio.holdNextPermissionRequest = true
        controller.startRecording(keyboardJobID: "job-opening")
        let openingSnap = bridge.snapshot()
        XCTAssertEqual(openingSnap.state, .starting)
        XCTAssertEqual(openingSnap.jobID, "job-opening")
        XCTAssertEqual(openingSnap.heartbeat, now)

        try await Task.sleep(for: .milliseconds(20))
        audio.resumePermission(granted: true)
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(controller.phase, .recording)

        // Queue a new cold-start URL handoff while the first recording is still active.
        now += 1.0
        controller.handleKeyboardLaunch(.startRecording(jobID: "job-queued", requestedAt: now, style: .casual))
        XCTAssertEqual(controller.pendingHandoff?.jobID, "job-queued")

        // Finishing the first recording transcribes it and automatically starts `job-queued`!
        controller.finishRecording()
        for _ in 0..<20 where bridge.snapshot().jobID != "job-queued" {
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertEqual(controller.phase, .recording)
        XCTAssertEqual(bridge.snapshot().jobID, "job-queued")
        XCTAssertNil(controller.pendingHandoff)
        controller.cancelCurrentJob()
    }
}

// MARK: - Test Doubles

@MainActor
private final class WindowedTextTarget: KeyboardTextTarget {
    var fullText: String
    let windowLimit: Int
    var autocapitalizationType: UITextAutocapitalizationType? = .sentences
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance?
    var smartQuotesType: UITextSmartQuotesType?
    var smartDashesType: UITextSmartDashesType?

    init(text: String, windowLimit: Int) {
        self.fullText = text
        self.windowLimit = windowLimit
    }

    var hasText: Bool { !fullText.isEmpty }
    var documentContextBeforeInput: String? { String(fullText.suffix(windowLimit)) }
    var documentContextAfterInput: String? { "" }

    func insertText(_ text: String) { fullText.append(text) }
    func deleteBackward() {
        if !fullText.isEmpty { fullText.removeLast() }
    }
}

@MainActor
private final class UTF16UnitDeletingTarget: KeyboardTextTarget {
    private var units: [UInt16]
    var autocapitalizationType: UITextAutocapitalizationType? = .sentences
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance?
    var smartQuotesType: UITextSmartQuotesType?
    var smartDashesType: UITextSmartDashesType?

    init(text: String) {
        self.units = Array(text.utf16)
    }

    var fullText: String { String(decoding: units, as: UTF16.self) }
    var hasText: Bool { !units.isEmpty }
    var documentContextBeforeInput: String? { fullText }
    var documentContextAfterInput: String? { "" }

    func insertText(_ text: String) { units.append(contentsOf: text.utf16) }
    func deleteBackward() {
        if !units.isEmpty { units.removeLast() }
    }
}

private final class ThrowingHQAudioSession: AudioSessionControlling {
    var connected: [Microphone]
    var throwsOnHQ: Bool
    var stripsHQOption = false
    var isOtherAudioPlaying = false
    private(set) var category: AVAudioSession.Category = .soloAmbient
    private(set) var mode: AVAudioSession.Mode = .default
    private(set) var categoryOptions: AVAudioSession.CategoryOptions = []
    private(set) var prefersNoInterruptionsFromSystemAlerts = false
    private(set) var setCategoryCount = 0
    private var allowsBluetooth = false

    init(connected: [Microphone], throwsOnHQ: Bool) {
        self.connected = connected
        self.throwsOnHQ = throwsOnHQ
    }

    var microphones: [Microphone] {
        connected.filter { allowsBluetooth || ($0.port != .bluetoothHFP && $0.port != .bluetoothLE) }
    }

    var currentInputs: [Microphone] { microphones }

    var isBluetoothHighQualityRecordingEnabled: Bool? {
        guard #available(iOS 26.0, *) else { return nil }
        return mode == .default && categoryOptions.contains(.bluetoothHighQualityRecording)
    }

    func setCategory(
        _ category: AVAudioSession.Category,
        mode: AVAudioSession.Mode,
        options: AVAudioSession.CategoryOptions
    ) throws {
        setCategoryCount += 1
        if #available(iOS 26.0, *), throwsOnHQ, options.contains(.bluetoothHighQualityRecording) {
            throw NSError(domain: NSOSStatusErrorDomain, code: -50)
        }
        self.category = category
        self.mode = mode
        var effective = options
        if #available(iOS 26.0, *), stripsHQOption {
            effective.remove(.bluetoothHighQualityRecording)
        }
        self.categoryOptions = effective
        self.allowsBluetooth = effective.contains(.allowBluetoothHFP)
    }

    func prefer(_: Microphone?) throws {}
    func setActive(_: Bool, options _: AVAudioSession.SetActiveOptions) throws {}
    func setAllowHapticsAndSystemSoundsDuringRecording(_: Bool) throws {}
    func setPrefersNoInterruptionsFromSystemAlerts(_ inValue: Bool) throws {
        prefersNoInterruptionsFromSystemAlerts = inValue
    }
}

@MainActor
private final class StubCapture: ActiveAudioCapture {
    let url: URL
    var isRecording = true
    var currentTime: TimeInterval = 1.2
    init(url: URL) {
        self.url = url
        FileManager.default.createFile(atPath: url.path, contents: Data("wav".utf8))
    }
    func normalizedPowerLevel() -> Float { 0.5 }
    func stop() { isRecording = false }
}

@MainActor
private final class GatedPermissionAudioManager: AudioManaging {
    var isKeepaliveRunning = false
    var holdNextPermissionRequest = false
    private var continuation: CheckedContinuation<Bool, Never>?
    var onSystemEvent: ((AudioSystemEvent) -> Void)?
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)?

    func requestPermission() async -> Bool {
        if holdNextPermissionRequest {
            holdNextPermissionRequest = false
            return await withCheckedContinuation { self.continuation = $0 }
        }
        return true
    }

    func resumePermission(granted: Bool) {
        continuation?.resume(returning: granted)
        continuation = nil
    }

    func startKeepalive() throws { isKeepaliveRunning = true }
    func stopKeepalive() { isKeepaliveRunning = false }
    func deactivateSession() { isKeepaliveRunning = false }
    func beginCapture(at url: URL, maxDuration _: TimeInterval, microphone _: MicrophoneChoice) throws -> any ActiveAudioCapture {
        isKeepaliveRunning = false
        return StubCapture(url: url)
    }
}

private actor QuickStubTranscriber: LocalTranscribing {
    nonisolated let engine: DictationEngine = .appleSpeech
    let languageName = "English"
    func prepare(progressHandler _: @escaping @Sendable (ModelPreparationProgress) -> Void) async throws {}
    func transcribe(_: URL) async throws -> String { "First dictation done." }
}