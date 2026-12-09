import CryptoKit
import UIKit
import XCTest
import zlib
@testable import HEX

final class CleanupV3Tests: XCTestCase {
    // MARK: - Fixtures & Helpers

    private static func fixtureJSON(
        prefixTokens: Bool = false,
        deleteOpeners: Bool = true,
        minPunctEditProb: Double = 0.5
    ) -> String {
        let zeros15 = "[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]"
        let trans15 = "[" + Array(repeating: zeros15, count: 15).joined(separator: ",") + "]"
        let zeros131 = "[" + Array(repeating: "0", count: 131).joined(separator: ",") + "]"
        let weight9x131 = "[" + Array(repeating: zeros131, count: 9).joined(separator: ",") + "]"
        return """
        {
          "schema_version": 3,
          "max_seq_len": 512,
          "expected_folded_matmuls": 45,
          "prefix_tokens": \(prefixTokens ? "true" : "false"),
          "action_crf": {"start": \(zeros15), "end": \(zeros15), "trans": \(trans15)},
          "punct_pair": {"weight": \(weight9x131), "bias": [0,0,0,0,0,0,0,0,0]},
          "decode": {"delete_openers": \(deleteOpeners ? "true" : "false"), "min_punct_edit_prob": \(minPunctEditProb)},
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
    }

    private static func testConfig(prefixTokens: Bool = false) throws -> CleanupV3Config {
        try CleanupV3Config.parse(fixtureJSON(prefixTokens: prefixTokens))
    }

    private static func keepLogits(count: Int) -> [CleanupV3Logits] {
        (0..<count).map { _ in
            var row = CleanupV3Logits()
            row.action[0] = 20
            row.casing[0] = 20
            row.span[0] = 20
            return row
        }
    }

    private static func tinyTokenizerJSON(prefixSpace: Bool = false, includePrefixTokens: Bool = true) throws -> String {
        var vocab: [String: Int] = [:]
        for (id, scalar) in BpeTokenizer.byteChars.enumerated() {
            vocab[String(scalar)] = id
        }
        var addedTokens: [[String: Any]] = []
        var nextID = 256
        for token in ["he", "hel", "lo", "hello"] {
            vocab[token] = nextID
            nextID += 1
        }
        for special in ["[CLS]", "[SEP]", "[MASK]"] {
            vocab[special] = nextID
            addedTokens.append(["id": nextID, "content": special])
            nextID += 1
        }
        if includePrefixTokens {
            for prefix in CleanupV3Config.requiredPrefixTokens {
                vocab[prefix] = nextID
                addedTokens.append(["id": nextID, "content": prefix])
                nextID += 1
            }
        }
        let payload: [String: Any] = [
            "added_tokens": addedTokens,
            "normalizer": ["type": "NFC"],
            "pre_tokenizer": [
                "type": "ByteLevel",
                "add_prefix_space": prefixSpace,
                "use_regex": true,
            ],
            "model": [
                "type": "BPE",
                "vocab": vocab,
                "merges": [["h", "e"], "he l", ["l", "o"], ["hel", "lo"]],
            ],
        ]
        let data = try JSONSerialization.data(withJSONObject: payload)
        return String(decoding: data, as: UTF8.self)
    }

    private static func tempDir(_ suffix: String) throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-cleanup-v3-\(suffix)-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    // MARK: - 1. Lossless Atomizer (`CleanupV3Atoms`)

    func testAtomsSplitLosslesslyAcrossCJKUrlsEmailsFlagsAndDashes() {
        let cjk = CleanupV3Atoms("  你好，world—um  ")
        XCTAssertEqual(cjk.leading, "  ")
        XCTAssertEqual(cjk.items.map(\.core), ["你", "好", "，", "world", "um"])
        XCTAssertEqual(cjk.items.map(\.trailingSep), ["", "", "", "—", "  "])
        XCTAssertEqual(cjk.modelWords(), ["你", "好", "，", "world—", "um"])

        let opaque = CleanupV3Atoms("--no-verify https://x.test/a--b a@b--c.io word--next")
        XCTAssertEqual(
            opaque.items.map(\.core),
            ["--no-verify", "https://x.test/a--b", "a@b--c.io", "word", "next"]
        )
        XCTAssertEqual(opaque.items[3].trailingSep, "--")

        for sample in [
            "",
            "   \t  ",
            "  So—um—the “useState”\t",
            "中文 and English。",
            "--no-verify  https://x.test/a--b",
            "“hi,” she said.",
        ] {
            let atoms = CleanupV3Atoms(sample)
            let rebuilt = atoms.leading + atoms.items.map { $0.core + $0.trailingSep }.joined()
            XCTAssertEqual(rebuilt, sample)
        }
    }

    // MARK: - 2. Byte-Level BPE, Prefix Tokens & Central-Margin Window Stitching

    func testBpeTokenizerPrefixTokensAndOverlappingCentralStitching() throws {
        let bpe = try BpeTokenizer.fromJSON(Self.tinyTokenizerJSON())
        XCTAssertEqual(bpe.encodeWord("hello"), [259])
        XCTAssertEqual(bpe.encodeWord("helo"), [257, UInt32(UInt8(ascii: "o"))])
        XCTAssertEqual(
            bpe.encodeWord("hello's,"),
            [259, UInt32(UInt8(ascii: "'")), UInt32(UInt8(ascii: "s")), UInt32(UInt8(ascii: ","))]
        )
        XCTAssertEqual(bpe.encodeWord("e\u{301}"), [0xC3, 0xA9])
        XCTAssertEqual(bpe.encodeWord("hello[MASK]lo"), [259, 262, 258])

        XCTAssertThrowsError(try BpeTokenizer.fromJSON(Self.tinyTokenizerJSON(prefixSpace: true)))
        XCTAssertThrowsError(try BpeTokenizer.fromJSON("{}"))

        let config = try CleanupV3Config.parse(Self.fixtureJSON(prefixTokens: true))
        var smallMaxConfig = config
        smallMaxConfig.maxSeqLen = 36

        let words = Array(repeating: "hello", count: 64)
        var windowRuns = 0
        var seenFirstWindowPrefix: [Int32] = []
        let stitched = try CleanupV3Engine.scoreWords(
            words,
            tokenizer: bpe,
            config: smallMaxConfig,
            asr: .apple,
            casual: true
        ) { ids in
            if windowRuns == 0 {
                seenFirstWindowPrefix = Array(ids.prefix(3))
            }
            windowRuns += 1
            return CleanupV3Config.widths.enumerated().map { headIdx, width in
                var flat = [Float](repeating: 0, count: ids.count * width)
                if headIdx == 0 {
                    for pos in 0..<ids.count {
                        flat[pos * width] = Float(pos)
                    }
                }
                return flat
            }
        }

        let appleID = try bpe.prefixID("<asr:apple>")
        let casualID = try bpe.prefixID("<style:casual>")
        XCTAssertEqual(seenFirstWindowPrefix, [Int32(bpe.clsID), appleID, casualID])
        XCTAssertEqual(windowRuns, 3)
        XCTAssertEqual(stitched.count, 64)
        // With 2 prefix tokens + CLS + SEP inside maxSeqLen=36 (room=32), local index i maps to token pos i+3.
        XCTAssertEqual(stitched[23].action[0], 26)
        XCTAssertEqual(stitched[24].action[0], 11)
        XCTAssertEqual(stitched[40].action[0], 11)
    }

    // MARK: - 3. Schema-3 Config, Head Validation & Span-CRF Posterior Gating

    func testSchema3ConfigAndSpanCRFGating() throws {
        let config = try Self.testConfig()
        XCTAssertEqual(config.expectedFoldedMatmuls, 45)
        XCTAssertEqual(CleanupV3Asr(engine: .parakeetV2), .parakeet)
        XCTAssertEqual(CleanupV3Asr(engine: .parakeetUltra), .parakeet)
        XCTAssertEqual(CleanupV3Asr(engine: .appleSpeech), .apple)
        XCTAssertEqual(CleanupV3Asr(engine: .onDeviceRecognizer), .apple)
        XCTAssertEqual(CleanupV3Asr(engine: .undecided), .qwen3)
        XCTAssertEqual(CleanupV3Asr(engine: .cohereNano), .qwen3)
        XCTAssertFalse(CleanupV3Asr.parakeet.punctuated)
        XCTAssertTrue(CleanupV3Asr.apple.punctuated)
        XCTAssertTrue(CleanupV3Asr.qwen3.punctuated)

        for (from, to) in [
            ("\"schema_version\": 3", "\"schema_version\": 4"),
            ("B_OPENER", "DELETE_OPENER"),
            ("\"max_seq_len\": 512", "\"max_seq_len\": 2"),
        ] {
            XCTAssertThrowsError(try CleanupV3Config.parse(Self.fixtureJSON().replacingOccurrences(of: from, with: to)))
        }
        XCTAssertThrowsError(try CleanupV3Logits.fromHeads([[Float](repeating: 0, count: 15)], count: 1))
        let validHeads = CleanupV3Config.widths.map { [Float](repeating: 0, count: 2 * $0) }
        XCTAssertEqual(try CleanupV3Logits.fromHeads(validHeads, count: 2).count, 2)
        var nanHeads = validHeads
        nanHeads[0][0] = .nan
        XCTAssertThrowsError(try CleanupV3Logits.fromHeads(nanHeads, count: 2))

        // Span-CRF gates whole contiguous non-KEEP spans by exact forward-backward posterior mass.
        let crf = CleanupV3CRF.actionCRF(CleanupV3CRF.zeros(size: 15), keepBias: 0)
        var e1 = [Float](repeating: -20, count: 15)
        var e2 = [Float](repeating: -20, count: 15)
        e1[0] = 0
        e1[4] = 0.2   // B_FILLER
        e2[0] = 0
        e2[6] = 0.2   // E_FILLER
        XCTAssertEqual(crf.viterbi([e1, e2]), [4, 6])
        XCTAssertEqual(crf.gated([e1, e2], floor: 0.70), [0, 0], "below joint posterior floor reverts whole span")
        XCTAssertEqual(crf.gated([e1, e2], floor: 0.55), [4, 6], "above joint posterior floor keeps whole span")
    }

    // MARK: - 4. Pure Safety Kernel & Surviving-Pair Delta Renderer

    func testAllKeepByteIdentitySafetyVetoesAndSurvivingPairReadout() throws {
        var config = try Self.testConfig()
        config.punctPair.bias[0] = 20

        for text in [
            "  So—um—the “useState”\t",
            "中文 and English。",
            "--no-verify  https://x.test/a--b",
            "“hi,” she said.",
        ] {
            let atoms = CleanupV3Atoms(text)
            let logits = Self.keepLogits(count: atoms.items.count)
            for asr in [CleanupV3Asr.qwen3, .apple] {
                let decoded = try CleanupV3Decoder.decode(
                    atoms: atoms,
                    logits: logits,
                    config: config,
                    asr: asr,
                    protectedTerms: CleanupV3ProtectedTerms()
                )
                XCTAssertEqual(decoded.rendered, text)
            }
        }

        // Surviving pair strips comma at deletion seam while locking camelCase identifier case/punct.
        do {
            let atoms = CleanupV3Atoms("We can, uh, ship")
            var logits = Self.keepLogits(count: 4)
            logits[2].action[0] = 0
            logits[2].action[3] = 20
            var c = try Self.testConfig()
            c.punctPair.bias[1] = 20
            let result = try CleanupV3Decoder.decode(
                atoms: atoms,
                logits: logits,
                config: c,
                asr: .qwen3,
                protectedTerms: CleanupV3ProtectedTerms()
            )
            XCTAssertEqual(result.rendered, "We can ship")
            XCTAssertEqual(result.states, [0, 0, 3, 0])

            let codeAtoms = CleanupV3Atoms("useState uh, works")
            var codeLogits = Self.keepLogits(count: 3)
            codeLogits[1].action[0] = 0
            codeLogits[1].action[3] = 20
            codeLogits[0].casing[0] = 0
            codeLogits[0].casing[3] = 20
            c.punctPair.bias[1] = 0
            c.punctPair.bias[3] = 20
            let codeResult = try CleanupV3Decoder.decode(
                atoms: codeAtoms,
                logits: codeLogits,
                config: c,
                asr: .qwen3,
                protectedTerms: CleanupV3ProtectedTerms()
            )
            XCTAssertEqual(codeResult.rendered, "useState works")
        }

        // Protected atom inside an unpaired restart restores the entire structural span.
        do {
            let atoms = CleanupV3Atoms("I useState now")
            var logits = Self.keepLogits(count: 3)
            logits[0].action = [Float](repeating: 0, count: 15)
            logits[0].action[8] = 20
            logits[1].action = [Float](repeating: 0, count: 15)
            logits[1].action[10] = 20
            let result = try CleanupV3Decoder.decode(
                atoms: atoms,
                logits: logits,
                config: try Self.testConfig(),
                asr: .qwen3,
                protectedTerms: CleanupV3ProtectedTerms()
            )
            XCTAssertEqual(result.rendered, "I useState now")
            XCTAssertEqual(result.states, [0, 0, 0])
            XCTAssertEqual(result.restored, 2)
        }

        // Tail terminal migration, Parakeet unpunctuated gap edits, and intact-only ITN spans.
        do {
            let atoms = CleanupV3Atoms("two hundred uh.")
            var logits = Self.keepLogits(count: 3)
            logits[0].span[0] = 0
            logits[0].span[1] = 20
            logits[1].span[0] = 0
            logits[1].span[2] = 20
            logits[2].action = [Float](repeating: 0, count: 15)
            logits[2].action[3] = 20
            var c = try Self.testConfig()
            c.punctPair.bias[3] = 20
            XCTAssertEqual(
                try CleanupV3Decoder.decode(
                    atoms: atoms,
                    logits: logits,
                    config: c,
                    asr: .qwen3,
                    protectedTerms: CleanupV3ProtectedTerms()
                ).rendered,
                "200."
            )

            // Deleting half of the BIO run cancels ITN formatting for the remainder.
            logits[1].action = [Float](repeating: 0, count: 15)
            logits[1].action[3] = 20
            c.punctPair.bias[3] = 0
            c.punctPair.bias[0] = 20
            XCTAssertEqual(
                try CleanupV3Decoder.decode(
                    atoms: atoms,
                    logits: logits,
                    config: c,
                    asr: .qwen3,
                    protectedTerms: CleanupV3ProtectedTerms()
                ).rendered,
                "two"
            )
        }
    }

    // MARK: - 5. ITN, 24-Hour Clocks, Split Ranges & Post Passes

    func testITN24HourClocksSplitRangesAndDeveloperPostPasses() {
        for (words, expected) in [
            (["twenty", "thirty", "hours"], "20:30"),
            (["twenty", "three", "thirty"], "23:30"),
            (["23", "59"], "23:59"),
            (["zero", "30"], "0:30"),
            (["18", "05"], "18:05"),
            (["18", "00"], "18:00"),
            (["seven", "thirty", "a.m."], "7:30 am"),
            (["seven", "thirty", "p.m."], "7:30 pm"),
        ] {
            XCTAssertEqual(CleanupV3ITN.number(words), expected, "\(words)")
        }
        XCTAssertEqual(CleanupV3ITN.number(["twenty", "one"]), "21")
        XCTAssertNil(CleanupV3ITN.number(["twenty", "thirty", "pm"]))
        for yearWords in [["twenty", "twenty", "six"], ["nineteen", "forty", "five"], ["twenty", "twenty"]] {
            XCTAssertFalse(CleanupV3ITN.number(yearWords)?.contains(":") ?? false)
        }

        for (heard, want) in [
            ("Let's meet on Thursday at 2.30.", "Let's meet on Thursday at 2:30."),
            ("from 09 to\t08,  30", "from 09:00 to\t08:30"),
            ("from 10 to 12, 15 to 17, 30 local", "from 10:00 to 12:15 to 17, 30 local"),
            ("at 0000", "at 00:00"),
            ("before 1800?", "before 18:00?"),
            ("2030 your time", "20:30 your time"),
            ("between 0 through 23, 05 utc", "between 0:00 through 23:05 utc"),
        ] {
            XCTAssertEqual(CleanupV3Clock.formatText(heard), want, heard)
        }
        for kept in [
            "in 2026",
            "by 2030",
            "since 1800",
            "port 1800",
            "at 1800 ms",
            "trading at 2.30 today",
            "Upgrade to version 2.30 today",
            "from 18 to 20, 30 people",
        ] {
            XCTAssertEqual(CleanupV3Clock.formatText(kept), kept, kept)
        }

        let vocab = CleanupV3Post.CompoundVocabulary(terms: [
            "CloudSync", "stream-kit", "NaN", "gRPC", "GPT4", "iOS", "InAn", "OnA",
        ])
        XCTAssertEqual(
            vocab.join("Handle n a n in g rpc on i os with gpt 4 and Cloud sync on stream kit."),
            "Handle NaN in gRPC on iOS with GPT4 and CloudSync on stream-kit."
        )
        XCTAssertEqual(
            vocab.join("Wait in an hour and put it on a shelf."),
            "Wait in an hour and put it on a shelf."
        )

        XCTAssertEqual(
            CleanupV3Post.finish("Hi Elena Morales, edit `src/rune_hud dot wgsl` on v two dot one and email Elena.morals at example dot com."),
            "Hi Elena Morales, edit `src/rune_hud.wgsl` on v2.1 and email elena.morales@example.com."
        )
        for proseTrap in ["put a dot on it", "section two dot one of the doc", "Check billing.ts at github.com"] {
            XCTAssertEqual(CleanupV3Post.finish(proseTrap), proseTrap, proseTrap)
        }
    }

    // MARK: - 6. Safe Zip Unpacker & Resumable Pinned Model Store

    private struct PackedEntry {
        var name: Data
        var contents: Data
        var deflate: Bool = true
        var mode: UInt32 = CleanupV3Archive.regularFileMode | 0o644
        var declaredSize: UInt32?
        var crcOverride: UInt32?
        var flags: UInt16 = 0
    }

    private static func rawDeflate(_ data: Data) throws -> Data {
        var stream = z_stream()
        let initRes = deflateInit2_(
            &stream,
            Z_DEFAULT_COMPRESSION,
            Z_DEFLATED,
            -MAX_WBITS,
            8,
            Z_DEFAULT_STRATEGY,
            ZLIB_VERSION,
            Int32(MemoryLayout<z_stream>.size)
        )
        XCTAssertEqual(initRes, Z_OK)
        defer { deflateEnd(&stream) }

        var out = Data()
        let chunkSize = 16 * 1024
        var buffer = [UInt8](repeating: 0, count: chunkSize)
        data.withUnsafeBytes { rawIn in
            stream.next_in = UnsafeMutablePointer<Bytef>(mutating: rawIn.bindMemory(to: Bytef.self).baseAddress)
            stream.avail_in = uInt(rawIn.count)
            var status: Int32 = Z_OK
            while status != Z_STREAM_END {
                var produced = 0
                buffer.withUnsafeMutableBufferPointer { outPtr in
                    stream.next_out = outPtr.baseAddress
                    stream.avail_out = uInt(chunkSize)
                    status = zlib.deflate(&stream, Z_FINISH)
                    produced = chunkSize - Int(stream.avail_out)
                }
                if produced > 0 {
                    out.append(contentsOf: buffer[0..<produced])
                }
            }
        }
        return out
    }

    private static func buildZip(_ entries: [PackedEntry]) throws -> Data {
        func appendLE16(_ v: UInt16, to d: inout Data) {
            d.append(UInt8(truncatingIfNeeded: v))
            d.append(UInt8(truncatingIfNeeded: v >> 8))
        }
        func appendLE32(_ v: UInt32, to d: inout Data) {
            d.append(UInt8(truncatingIfNeeded: v))
            d.append(UInt8(truncatingIfNeeded: v >> 8))
            d.append(UInt8(truncatingIfNeeded: v >> 16))
            d.append(UInt8(truncatingIfNeeded: v >> 24))
        }

        var out = Data()
        var directory = Data()
        for entry in entries {
            let packed = entry.deflate ? try rawDeflate(entry.contents) : entry.contents
            let crc = entry.crcOverride ?? CleanupV3Archive.computeCRC32(entry.contents)
            let size = entry.declaredSize ?? UInt32(entry.contents.count)
            let method = entry.deflate ? CleanupV3Archive.deflated : CleanupV3Archive.stored
            let offset = UInt32(out.count)

            var shared = Data()
            appendLE16(20, to: &shared)
            appendLE16(entry.flags, to: &shared)
            appendLE16(method, to: &shared)
            appendLE32(0, to: &shared)
            appendLE32(crc, to: &shared)
            appendLE32(UInt32(packed.count), to: &shared)
            appendLE32(size, to: &shared)
            appendLE16(UInt16(entry.name.count), to: &shared)
            appendLE16(0, to: &shared)

            appendLE32(CleanupV3Archive.localHeader, to: &out)
            out.append(shared)
            out.append(entry.name)
            out.append(packed)

            appendLE32(CleanupV3Archive.centralHeader, to: &directory)
            appendLE16((CleanupV3Archive.unixCreator << 8) | 20, to: &directory)
            directory.append(shared)
            appendLE16(0, to: &directory)
            appendLE16(0, to: &directory)
            appendLE16(0, to: &directory)
            appendLE32(entry.mode << 16, to: &directory)
            appendLE32(offset, to: &directory)
            directory.append(entry.name)
        }

        let cdStart = UInt32(out.count)
        out.append(directory)
        appendLE32(CleanupV3Archive.endOfCentral, to: &out)
        appendLE16(0, to: &out)
        appendLE16(0, to: &out)
        appendLE16(UInt16(entries.count), to: &out)
        appendLE16(UInt16(entries.count), to: &out)
        appendLE32(UInt32(directory.count), to: &out)
        appendLE32(cdStart, to: &out)
        appendLE16(0, to: &out)
        return out
    }

    func testSafeZipUnpackerAndModelStoreInstallation() async throws {
        let scratch = try Self.tempDir("archive")
        defer { try? FileManager.default.removeItem(at: scratch) }

        let limits = CleanupV3Archive.Limits(entries: 16, bytes: 1 << 20)
        for badName in [
            "../evil",
            "cleanup-v3/../../evil",
            "cleanup-v3/./evil",
            "cleanup-v3//evil",
            "/tmp/evil",
            "cleanup-v3\\..\\evil",
            "other/evil",
            "cleanup-v3/nul\0byte",
        ] {
            XCTAssertNil(CleanupV3Archive.pathUnder(badName, root: "cleanup-v3"), badName)
        }

        // Reject symlink, encrypted entry, zip bomb, and CRC mismatch.
        let symlinkZip = try Self.buildZip([
            PackedEntry(name: Data("cleanup-v3/link".utf8), contents: Data("/etc/passwd".utf8), deflate: false, mode: 0o120_777),
        ])
        let bombZip = try Self.buildZip([
            PackedEntry(name: Data("cleanup-v3/bomb".utf8), contents: Data(repeating: 0, count: 20_000), declaredSize: 10),
        ])
        let crcZip = try Self.buildZip([
            PackedEntry(name: Data("cleanup-v3/file".utf8), contents: Data("weights".utf8), crcOverride: 1),
        ])
        for (idx, badData) in [symlinkZip, bombZip, crcZip].enumerated() {
            let zipURL = scratch.appendingPathComponent("bad-\(idx).zip")
            let outURL = scratch.appendingPathComponent("out-\(idx)", isDirectory: true)
            try badData.write(to: zipURL)
            try FileManager.default.createDirectory(at: outURL, withIntermediateDirectories: true)
            XCTAssertThrowsError(
                try CleanupV3Archive.unpack(archive: zipURL, destination: outURL, root: "cleanup-v3", limits: limits)
            )
        }

        // Resumable `.partial` install + `.pin` receipt + recursive weight-hash `.mlmodelc` invalidation.
        let tokJSON = try Self.tinyTokenizerJSON()
        let runJSON = Self.fixtureJSON(prefixTokens: true)
        let validZip = try Self.buildZip([
            PackedEntry(name: Data("cleanup-v3/".utf8), contents: Data(), deflate: false, mode: CleanupV3Archive.directoryMode | 0o755),
            PackedEntry(name: Data("cleanup-v3/tokenizer.json".utf8), contents: Data(tokJSON.utf8)),
            PackedEntry(name: Data("cleanup-v3/runtime.json".utf8), contents: Data(runJSON.utf8)),
            PackedEntry(name: Data("cleanup-v3/CleanupTaggerV3.mlpackage/".utf8), contents: Data(), deflate: false, mode: CleanupV3Archive.directoryMode | 0o755),
            PackedEntry(name: Data("cleanup-v3/CleanupTaggerV3.mlpackage/Manifest.json".utf8), contents: Data("{\"v\":1}".utf8), deflate: false),
            PackedEntry(name: Data("cleanup-v3/CleanupTaggerV3.mlpackage/weights.bin".utf8), contents: Data(repeating: 7, count: 4096)),
        ])
        let sha = SHA256.hash(data: validZip).map { String(format: "%02x", $0) }.joined()
        let artifact = CleanupV3ModelStore.Artifact(
            tag: "model-cleanup-tagger-3",
            asset: "HexCleanupTagger-3-macos.zip",
            bytes: Int64(validZip.count),
            sha256: sha,
            root: "cleanup-v3",
            name: "HexCleanupTagger-3-macos"
        )
        let modelsDir = scratch.appendingPathComponent("models", isDirectory: true)

        // 1. Offline failure leaves `.partial` on disk and `cleanup-v3` absent.
        struct OfflineError: Error {}
        do {
            _ = try await CleanupV3ModelStore.installFolder(
                artifact: artifact,
                modelsDir: modelsDir,
                isReady: { CleanupV3ModelStore.isInstalled(in: $0, requirePin: true, artifact: artifact) }
            ) { partial in
                try validZip.prefix(64).write(to: partial)
                throw OfflineError()
            }
            XCTFail("expected offline failure")
        } catch is OfflineError {}
        XCTAssertFalse(CleanupV3ModelStore.isInstalled(
            in: modelsDir.appendingPathComponent("cleanup-v3"),
            requirePin: true,
            artifact: artifact
        ))

        // 2. Resumed install sees the 64-byte `.partial`, completes, writes `.pin`, and removes `.partial`.
        let installed = try await CleanupV3ModelStore.installFolder(
            artifact: artifact,
            modelsDir: modelsDir,
            isReady: { CleanupV3ModelStore.isInstalled(in: $0, requirePin: true, artifact: artifact) }
        ) { partial in
            XCTAssertEqual(CleanupV3ModelStore.fileSize(of: partial), 64)
            try validZip.write(to: partial)
        }
        XCTAssertTrue(CleanupV3ModelStore.isInstalled(in: installed, requirePin: true, artifact: artifact))
        XCTAssertFalse(FileManager.default.fileExists(atPath: artifact.partialURL(in: modelsDir).path))

        // 3. Updating `weights.bin` alone (with identical `Manifest.json`) invalidates cached `.mlmodelc`.
        var compiles = 0
        let compileStub: (URL, URL) throws -> Void = { _, staging in
            compiles += 1
            try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        }
        let firstCompiled = try CleanupV3ModelStore.resolveCompiledModelURL(in: installed, compile: compileStub)
        let cachedCompiled = try CleanupV3ModelStore.resolveCompiledModelURL(in: installed, compile: compileStub)
        XCTAssertEqual(firstCompiled, cachedCompiled)
        XCTAssertEqual(compiles, 1)

        try Data(repeating: 9, count: 4096).write(
            to: installed.appendingPathComponent("CleanupTaggerV3.mlpackage/weights.bin")
        )
        let secondCompiled = try CleanupV3ModelStore.resolveCompiledModelURL(in: installed, compile: compileStub)
        XCTAssertNotEqual(firstCompiled, secondCompiled)
        XCTAssertEqual(compiles, 2)
        XCTAssertFalse(FileManager.default.fileExists(atPath: firstCompiled.path))
    }

    // MARK: - 6b. Typing model (Labs › Smart context autocorrect): tokenizer table and install

    /// A small tokenizer in the typing model's format: its four special tokens, the 256 byte
    /// tokens, then one token a merge, in rank order.
    private static func typingTokenizerJSON(
        merges: [(String, String)], normalizer: String = "NFC", pattern: String = TypingLMTokenizer.pattern
    ) throws -> Data {
        let specials = ["<|begin_of_text|>", "<|end_of_text|>", "<|pad|>", "<|endoftext|>"]
        var vocab: [String: Int] = [:]
        for special in specials { vocab[special] = vocab.count }
        for scalar in BpeTokenizer.byteChars { vocab[String(scalar)] = vocab.count }
        for (left, right) in merges where vocab[left + right] == nil { vocab[left + right] = vocab.count }
        let payload: [String: Any] = [
            "version": "1.0",
            "added_tokens": specials.enumerated().map { ["id": $0.offset, "content": $0.element, "special": true] },
            "normalizer": ["type": normalizer],
            "pre_tokenizer": [
                "type": "Sequence",
                "pretokenizers": [
                    ["type": "Split", "pattern": ["Regex": pattern], "behavior": "Isolated", "invert": false],
                    ["type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": false],
                ],
            ],
            "model": ["type": "BPE", "vocab": vocab, "merges": merges.map { [$0.0, $0.1] }],
        ]
        return try JSONSerialization.data(withJSONObject: payload)
    }

    func testTypingTokenizerTableSplitsAndMergesAsTheTrainerDoes() throws {
        func char(_ byte: Int) -> String { String(BpeTokenizer.byteChars[byte]) }
        let space = char(0x20), tab = char(0x0B)
        let merges: [(String, String)] = [
            ("t", "h"), (space, "th"), (space + "th", "e"), ("h", "e"), ("'", "s"),
            ("a", "b"), ("b", "c"), ("ab", "c"), ("x", "x"),
            ("c", "a"), ("ca", "f"), (char(0xC3), char(0xA9)), ("caf", char(0xC3) + char(0xA9)),
            (tab, "!"),
        ]
        let json = try Self.typingTokenizerJSON(merges: merges)
        let table = try TypingLMTokenizer.compile(tokenizerJSON: json)
        let tokenizer = try XCTUnwrap(TypingLMTokenizer(table: table))
        // Ids: the specials, then a byte's is 4 more than the byte, then the merges in order.
        func byte(_ character: Character) -> Int32 { Int32(4 + Int(character.asciiValue!)) }
        let merged: (Int) -> Int32 = { Int32(260 + $0) }
        XCTAssertEqual(tokenizer.vocabSize, 260 + merges.count)
        XCTAssertEqual(tokenizer.bos, 0)
        XCTAssertEqual(tokenizer.eos, 1)
        XCTAssertEqual(tokenizer.pad, 2)

        // A word after a space is one piece with its space; at the start of a text it has none.
        XCTAssertEqual(tokenizer.encode(" the"), [merged(2)])
        XCTAssertEqual(tokenizer.encode(word: "the"), [merged(2)])
        XCTAssertEqual(tokenizer.encode(word: "the", startsText: true), [merged(0), byte("e")], "th wins the tie on rank, he comes later")
        XCTAssertEqual(tokenizer.text(of: merged(2)), " the")
        // The lowest-ranked pair merges first, the leftmost of equals first.
        XCTAssertEqual(tokenizer.encode("abcb"), [merged(7), byte("b")])
        XCTAssertEqual(tokenizer.encode("bcab"), [merged(6), merged(5)])
        XCTAssertEqual(tokenizer.encode("xxx"), [merged(8), byte("x")])
        // A contraction's ending is its own piece, so its token never joins the word.
        XCTAssertEqual(tokenizer.encode(word: "ab's"), [Int32(4 + 0x20), merged(5), merged(4)])
        XCTAssertEqual(tokenizer.encode("the the"), [merged(0), byte("e"), merged(2)])
        // Decomposed accents read as composed ones (NFC).
        XCTAssertEqual(tokenizer.encode("cafe\u{301}"), [merged(12)])
        XCTAssertEqual(tokenizer.encode("caf\u{E9}"), [merged(12)])
        // A vertical tab is a space to the trainer's pattern: a piece of its own, never merged
        // with the mark after it, though that pair is a merge.
        XCTAssertEqual(tokenizer.encode("\u{0B}!"), [Int32(4 + 0x0B), byte("!")])
        // Special tokens are never read out of text: only their characters.
        let literal = tokenizer.encode("<|pad|>")
        XCTAssertGreaterThan(literal.count, 1)
        XCTAssertFalse(literal.contains(2))
        XCTAssertEqual(tokenizer.encode(""), [])
        XCTAssertEqual(tokenizer.encode(word: ""), [])

        // The keyboard maps the table from a file; it reads the same.
        let scratch = try Self.tempDir("typing-tokenizer")
        defer { try? FileManager.default.removeItem(at: scratch) }
        let file = scratch.appendingPathComponent(TypingLMModelStore.tokenizerTableName)
        try table.write(to: file)
        let mapped = try XCTUnwrap(TypingLMTokenizer(url: file))
        for text in [" the", "abcb", "bcab", "xxx", "the the", "cafe\u{301} ab's", "<|pad|>", "\u{0B}!"] {
            XCTAssertEqual(mapped.encode(text), tokenizer.encode(text), text)
        }
        // A cut or foreign file is no table.
        try table.prefix(table.count - 3).write(to: file)
        XCTAssertNil(TypingLMTokenizer(url: file))
        XCTAssertNil(TypingLMTokenizer(table: Data(repeating: 0, count: 64)))

        // A tokenizer that normalizes or splits another way is refused, not guessed at.
        XCTAssertThrowsError(try TypingLMTokenizer.compile(tokenizerJSON: Self.typingTokenizerJSON(merges: merges, normalizer: "NFKC")))
        XCTAssertThrowsError(try TypingLMTokenizer.compile(tokenizerJSON: Self.typingTokenizerJSON(merges: merges, pattern: "\\s+")))
        XCTAssertThrowsError(try TypingLMTokenizer.compile(tokenizerJSON: Data("{}".utf8)))
    }

    /// The real vocabulary against the trainer's own tokenizer: every case in
    /// `tokenizer-parity.json` (written beside the release by its exporter) must come out
    /// with the same ids. Opt-in: `HEX_TYPING_LM_DIR` names the model's folder.
    func testTypingTokenizerMatchesTheTrainerOnTheRealVocabulary() throws {
        guard let folder = ProcessInfo.processInfo.environment["HEX_TYPING_LM_DIR"], !folder.isEmpty else {
            throw XCTSkip("set HEX_TYPING_LM_DIR to a folder with tokenizer.json and tokenizer-parity.json")
        }
        struct Cases: Decodable {
            struct Context: Decodable { let text: String; let ids: [Int32] }
            struct Candidate: Decodable { let word: String; let is_start: Bool; let ids: [Int32] }
            let context_cases: [Context]
            let candidate_cases: [Candidate]
            let eval_cases: [Context]
        }
        let directory = URL(fileURLWithPath: folder, isDirectory: true)
        let json = try Data(contentsOf: directory.appendingPathComponent(TypingLMModelStore.tokenizerName))
        let table = try TypingLMTokenizer.compile(tokenizerJSON: json)
        let tokenizer = try XCTUnwrap(TypingLMTokenizer(table: table))
        XCTAssertEqual(tokenizer.vocabSize, 48_128)
        XCTAssertEqual(tokenizer.bos, 0)
        XCTAssertEqual(tokenizer.pad, 2)
        let cases = try JSONDecoder().decode(
            Cases.self, from: Data(contentsOf: directory.appendingPathComponent("tokenizer-parity.json"))
        )
        var mismatches: [String] = []
        for item in cases.context_cases + cases.eval_cases where tokenizer.encode(item.text) != item.ids {
            // The trainer's tokenizer reads a special token out of text; Hex never does.
            if item.text.contains("<|") {
                XCTAssertFalse(tokenizer.encode(item.text).contains { $0 < 4 }, item.text)
                continue
            }
            mismatches.append(item.text)
        }
        for item in cases.candidate_cases where tokenizer.encode(word: item.word, startsText: item.is_start) != item.ids {
            mismatches.append("\(item.is_start ? "^" : "_")\(item.word)")
        }
        let total = cases.context_cases.count + cases.eval_cases.count + cases.candidate_cases.count
        print("HEX-TYPING-TOKENIZER cases=\(total) mismatches=\(mismatches.count) table=\(table.count) bytes")
        XCTAssertGreaterThan(total, 1_500)
        XCTAssertEqual(mismatches, [])
    }

    func testTypingModelInstallVerifiesBeforeUnpackingCompilesAndMarksCompleteLast() async throws {
        let scratch = try Self.tempDir("typing-model")
        defer { try? FileManager.default.removeItem(at: scratch) }
        let fm = FileManager.default
        let tokenizerJSON = try Self.typingTokenizerJSON(merges: [("t", "h")])
        func archive(extra: [PackedEntry] = []) throws -> Data {
            try Self.buildZip([
                PackedEntry(name: Data("HexTypingLM.mlpackage/Manifest.json".utf8), contents: Data("{\"v\":1}".utf8), deflate: false),
                PackedEntry(name: Data("HexTypingLM.mlpackage/Data/weights.bin".utf8), contents: Data(repeating: 7, count: 8192)),
                PackedEntry(name: Data("tokenizer.json".utf8), contents: tokenizerJSON),
                PackedEntry(name: Data("metadata.json".utf8), contents: Data("{\"quantization\":\"fp16\"}".utf8)),
                PackedEntry(name: Data("LICENSES.md".utf8), contents: Data("ODC-By 1.0, Apache 2.0".utf8)),
            ] + extra)
        }
        let zip = try archive()
        func release(_ data: Data, sha256: String? = nil) -> TypingLMModelStore.Release {
            TypingLMModelStore.Release(
                tag: "ios-typing-lm-v1", asset: "HexTypingLM-38M-v1-fp16.zip", bytes: Int64(data.count),
                sha256: sha256 ?? SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            )
        }
        let pinned = release(zip)
        let root = scratch.appendingPathComponent("models", isDirectory: true)
        let target = root.appendingPathComponent(TypingLMModelStore.folderName, isDirectory: true)
        let partial = TypingLMInstaller.partialURL(for: pinned, in: root)
        var compiles = 0
        let compile: (URL) async throws -> URL = { package in
            compiles += 1
            XCTAssertTrue(fm.fileExists(atPath: package.appendingPathComponent("Data/weights.bin").path))
            let compiled = scratch.appendingPathComponent("compiled-\(compiles).mlmodelc", isDirectory: true)
            try fm.createDirectory(at: compiled, withIntermediateDirectories: true)
            try Data("mil".utf8).write(to: compiled.appendingPathComponent("model.mil"))
            return compiled
        }
        func assertNothingInstalled(_ message: String) {
            XCTAssertNil(TypingLMModelStore.installed(in: target, release: pinned, requiresMarker: true), message)
            XCTAssertFalse(fm.fileExists(atPath: target.path), message)
            XCTAssertEqual(compiles, 0, message)
        }

        // 1. A file of another size is deleted before anything is read from it.
        do {
            try await TypingLMInstaller.install(release: pinned, root: root, fetch: { try (zip + Data([0])).write(to: $0) }, compile: compile)
            XCTFail("a longer file installed")
        } catch let error as TypingLMInstaller.InstallError {
            XCTAssertEqual(error, .sizeMismatch(got: Int64(zip.count) + 1, expected: Int64(zip.count)))
        }
        XCTAssertFalse(fm.fileExists(atPath: partial.path))
        assertNothingInstalled("wrong size")

        // 2. So is one of the right size with another digest.
        let other = release(zip, sha256: String(repeating: "0", count: 64))
        do {
            try await TypingLMInstaller.install(release: other, root: root, fetch: { try zip.write(to: $0) }, compile: compile)
            XCTFail("another digest installed")
        } catch let error as TypingLMInstaller.InstallError {
            XCTAssertEqual(error, .checksumMismatch)
        }
        XCTAssertFalse(fm.fileExists(atPath: TypingLMInstaller.partialURL(for: other, in: root).path))
        assertNothingInstalled("wrong digest")

        // 3. A zip with anything beside the release's four entries unpacks nothing.
        let padded = try archive(extra: [PackedEntry(name: Data("extra.sh".utf8), contents: Data("echo".utf8))])
        do {
            try await TypingLMInstaller.install(release: release(padded), root: root, fetch: { try padded.write(to: $0) }, compile: compile)
            XCTFail("a zip with a stray file installed")
        } catch is CleanupV3Archive.ArchiveError {}
        assertNothingInstalled("stray entry")

        // 4. A package that doesn't compile leaves nothing behind either.
        struct CompileError: Error {}
        do {
            try await TypingLMInstaller.install(release: pinned, root: root, fetch: { try zip.write(to: $0) }, compile: { _ in throw CompileError() })
            XCTFail("an uncompiled package installed")
        } catch let error as TypingLMInstaller.InstallError {
            guard case .compileFailed = error else { return XCTFail("\(error)") }
        }
        assertNothingInstalled("compile failed")
        XCTAssertEqual(try fm.contentsOfDirectory(atPath: root.path), [], "no staging folder or zip is left")

        // 5. The release itself: verified, unpacked, compiled here, marked complete last.
        var saidPreparing = false
        let installed = try await TypingLMInstaller.install(
            release: pinned, root: root, fetch: { try zip.write(to: $0) }, compile: compile, preparing: { saidPreparing = true }
        )
        XCTAssertEqual(installed, target)
        XCTAssertTrue(saidPreparing)
        XCTAssertEqual(compiles, 1)
        let found = try XCTUnwrap(TypingLMModelStore.installed(in: target, release: pinned, requiresMarker: true))
        XCTAssertEqual(found.model.lastPathComponent, pinned.compiledName)
        XCTAssertTrue(pinned.compiledName.hasPrefix("HexTypingLM.") && pinned.compiledName.hasSuffix(".mlmodelc"))
        XCTAssertEqual(found.tokenizer.lastPathComponent, TypingLMModelStore.tokenizerTableName)
        XCTAssertEqual(found.quantization, "fp16")
        XCTAssertNotNil(TypingLMTokenizer(url: found.tokenizer), "the keyboard's tokenizer table was written")
        XCTAssertEqual(
            try String(contentsOf: target.appendingPathComponent(TypingLMModelStore.completeMarker), encoding: .utf8), pinned.sha256
        )
        XCTAssertFalse(fm.fileExists(atPath: target.appendingPathComponent(TypingLMModelStore.packageName).path), "the raw package is deleted")
        XCTAssertFalse(fm.fileExists(atPath: partial.path), "the zip is deleted")
        XCTAssertEqual(
            Set(try fm.contentsOfDirectory(atPath: target.path)),
            [pinned.compiledName, "tokenizer.json", "tokenizer.hxtk", "metadata.json", "LICENSES.md", ".complete"]
        )
        // Installed already: nothing is fetched or compiled again.
        try await TypingLMInstaller.install(release: pinned, root: root, fetch: { _ in XCTFail("fetched again") }, compile: compile)
        XCTAssertEqual(compiles, 1)
        // Another release never loads this copy, and a folder without its marker is no model.
        XCTAssertNil(TypingLMModelStore.installed(in: target, release: other, requiresMarker: true))
        try fm.removeItem(at: target.appendingPathComponent(TypingLMModelStore.completeMarker))
        XCTAssertNil(TypingLMModelStore.installed(in: target, release: pinned, requiresMarker: true))
        // An override folder (the simulator's) is taken as it is, whatever its compiled copy is called.
        XCTAssertEqual(TypingLMModelStore.installed(in: target, release: other, requiresMarker: false)?.model.lastPathComponent, pinned.compiledName)

        // 6. Remove frees what it took and leaves nothing to load.
        let freed = TypingLMInstaller.remove(release: pinned, root: root)
        XCTAssertGreaterThan(freed, Int64(tokenizerJSON.count))
        XCTAssertFalse(fm.fileExists(atPath: target.path))
        XCTAssertEqual(TypingLMInstaller.remove(release: pinned, root: root), 0)
    }
    /// The release itself, through everything a download goes through after its last byte: the
    /// zip Hex pins must be this file (its size and digest), unpack with nothing left over,
    /// compile, and load in the keyboard's runtime, which then answers a word boundary and a
    /// clause. Opt-in: `HEX_TYPING_LM_ZIP` is the path of the release's zip
    /// (`HexTypingLM-38M-v1-fp16.zip`).
    @MainActor
    func testTypingModelReleaseInstallsFromItsZipAndAnswers() async throws {
        guard let path = ProcessInfo.processInfo.environment["HEX_TYPING_LM_ZIP"], !path.isEmpty else {
            throw XCTSkip("set HEX_TYPING_LM_ZIP to the release's zip")
        }
        let scratch = try Self.tempDir("typing-release")
        defer { try? FileManager.default.removeItem(at: scratch) }
        let release = TypingLMModelStore.release
        let root = scratch.appendingPathComponent("models", isDirectory: true)
        let started = CACurrentMediaTime()
        let copy: @Sendable (URL) async throws -> Void = { try FileManager.default.copyItem(at: URL(fileURLWithPath: path), to: $0) }
        let target = try await TypingLMInstaller.install(release: release, root: root, fetch: copy)
        let installSeconds = CACurrentMediaTime() - started
        let installed = try XCTUnwrap(TypingLMModelStore.installed(in: target, release: release, requiresMarker: true))
        XCTAssertEqual(installed.model.lastPathComponent, release.compiledName)
        // 16-bit weights, so the keyboard's first load fits even a 6 GB iPhone's 131 MB
        // keyboard, just opened or after it has dictated.
        XCTAssertEqual(installed.quantization, "fp16")
        let mb = TypingLMBudget.megabyte
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 33 * mb, available: 98 * mb, firstLoad: true, quantization: installed.quantization))
        XCTAssertTrue(TypingLMBudget.allowsLoad(footprint: 56 * mb, available: 75 * mb, firstLoad: true, quantization: installed.quantization))
        XCTAssertEqual(
            Set(try FileManager.default.contentsOfDirectory(atPath: target.path)),
            [release.compiledName, "tokenizer.json", "tokenizer.hxtk", "metadata.json", "LICENSES.md", ".complete"]
        )
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), [TypingLMModelStore.folderName], "the zip and the staging folder are gone")
        let tokenizer = try XCTUnwrap(TypingLMTokenizer(url: installed.tokenizer))
        XCTAssertEqual(tokenizer.vocabSize, 48_128)

        let suite = "CleanupV3Tests-typing-release-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = KeyboardNeuralLM(execution: .immediate, locate: { installed }, shared: defaults, local: defaults, requiresNeuralEngine: false)
        let loadStarted = CACurrentMediaTime()
        model.warmUp()
        XCTAssertEqual(model.status, .ready)
        let loadSeconds = CACurrentMediaTime() - loadStarted

        // Going forward: after "how can we fix", "this" far ahead of "thus".
        model.prefetchBoundary(leftContext: "how can we fix ")
        let odds = try XCTUnwrap(model.snapshot(leftContext: "how can we fix "))
        let this = try XCTUnwrap(odds.logProb(of: "this")), thus = try XCTUnwrap(odds.logProb(of: "thus"))
        XCTAssertGreaterThan(this - thus, 6)
        // Looking back: the apostrophe the letters leave out, once the next word says so.
        let answered = expectation(description: "clause")
        final class Answer: @unchecked Sendable { var gain = 0.0 }
        let answer = Answer()
        model.scoreClause(left: "it was my ", candidates: ["moms", "mom's"], right: "birthday") { scores in
            answer.gain = (scores?["mom's"] ?? -.infinity) - (scores?["moms"] ?? 0)
            answered.fulfill()
        }
        await fulfillment(of: [answered], timeout: 10)
        let gain = answer.gain
        XCTAssertGreaterThan(gain, 3)
        print(String(
            format: "HEX-TYPING-LM-RELEASE bytes=%lld quantization=%@ install=%.2fs load=%.2fs this-thus=%.1f moms=%.1f on-disk=%lld",
            release.bytes, installed.quantization ?? "?", installSeconds, loadSeconds, this - thus, gain,
            KeyboardParakeetDownload.bytesOnDisk(target)
        ))
        model.unload()
        XCTAssertGreaterThan(TypingLMInstaller.remove(release: release, root: root), 60_000_000)
        XCTAssertFalse(FileManager.default.fileExists(atPath: target.path))
    }
    // MARK: - 7. Engine Budget, Gating & DictationController Integration

    func testEngineTimeoutBudgetAndConsistentCleanupTaggerSettingsGating() async throws {
        XCTAssertEqual(CleanupV3Budget.forText("um so we ship", loaded: false), .loading)
        XCTAssertEqual(CleanupV3Budget.forText("um so we ship", loaded: true), .warm(0.350))
        let twoWindows = Array(repeating: "word", count: 301).joined(separator: " ")
        XCTAssertEqual(CleanupV3Budget.forText(twoWindows, loaded: true), .warm(0.600))

        let slowEngine = CleanupV3Engine(
            scorer: { words, _, _ in
                Thread.sleep(forTimeInterval: 0.080)
                return (Self.keepLogits(count: words.count), try Self.testConfig())
            },
            budget: 0.005
        )
        let timedOut = await slowEngine.clean("Um, so we ship.")
        XCTAssertNil(timedOut, "expired cleanup budget fails open cleanly")

        // DictationPipeline.run must NOT invoke cleanupOverride when cleanupTagger is false!
        let disabledStages = await DictationPipeline(
            style: .polished,
            language: "en-US",
            numbersAsDigits: true,
            cleanupTagger: false
        ).run("Test one two three and five point five", cleanupOverride: { _ in
            XCTFail("cleanupOverride must never run when CleanupTaggerSettings is disabled")
            return "WRONG"
        })
        XCTAssertEqual(disabledStages.tagged, "Test 1, 2, 3 and 5.5")
    }

    @MainActor
    func testDictationControllerPassesEngineAndStyleToCleanupV3AndHonorsDisableSwitch() async throws {
        final class SpyCleanupV3: CleanupV3Cleaning, @unchecked Sendable {
            private let lock = NSLock()
            private(set) var calls: [(text: String, engine: DictationEngine, style: DictationStyle, terms: [String])] = []
            func prepare() {}
            func unload() {}
            func clean(
                _ text: String,
                engine: DictationEngine,
                style: DictationStyle,
                protectedTerms: [String]
            ) async -> String? {
                lock.withLock {
                    calls.append((text, engine, style, protectedTerms))
                }
                return "Cleaned by v3"
            }
        }

        let suite = "hex.tests.v3ctrl.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let settings = CleanupTaggerSettings(defaults: defaults)
        let vocab = CustomVocabularySettings(defaults: defaults)
        vocab.terms = ["CloudSync"]
        vocab.isEnabled = true

        let spy = SpyCleanupV3()
        let audio = StubV3AudioManager()
        let transcriber = StubV3Transcriber(output: "Um switch to cloud sync")
        let controller = DictationController(
            audio: audio,
            keyboardBridge: KeyboardBridge(defaults: defaults),
            transcriber: transcriber,
            transcriberFactory: { transcriber },
            now: { 1_700_000_000 },
            autoPrepareOnInit: false,
            cleanupSettings: AppleIntelligenceCleanupSettings(defaults: defaults),
            cleanupTagger: spy,
            cleanupTaggerSettings: settings,
            customVocabularySettings: vocab,
            typingJournalSettings: TypingJournalSettings(defaults: defaults)
        )
        controller.prepareModel()
        try await Task.sleep(for: .milliseconds(30))

        // Enabled + casual style: passes `.parakeetV2`, `.casual`, and `["CloudSync"]`.
        settings.isEnabled = true
        controller.startRecording(keyboardJobID: "v3-on", styleOverride: .casual)
        try await Task.sleep(for: .milliseconds(30))
        controller.finishRecording()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(spy.calls.count, 1)
        XCTAssertEqual(spy.calls.first?.engine, .parakeetV2)
        XCTAssertEqual(spy.calls.first?.style, .casual)
        XCTAssertEqual(spy.calls.first?.terms, ["CloudSync"])
        XCTAssertEqual(controller.transcript, "cleaned by v3")

        // Disabled: never calls `CleanupV3Cleaning.clean`, even when injected!
        settings.isEnabled = false
        controller.startRecording(keyboardJobID: "v3-off", styleOverride: .casual)
        try await Task.sleep(for: .milliseconds(30))
        controller.finishRecording()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(spy.calls.count, 1, "disabled CleanupTaggerSettings never runs CleanupV3")
        XCTAssertEqual(controller.transcript, "switch to CloudSync")
    }

    /// The 30 MB cleanup model downloads by itself only on Wi-Fi, so a cellular-only iPhone opts
    /// in once and still gets it; the opt-in is kept, and the flag the app reads honours it.
    func testCellularOptInLetsTheCleanupModelDownloadOnAnyConnection() throws {
        let suite = "hex.tests.v3cellular.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let settings = CleanupTaggerSettings(defaults: defaults)
        XCTAssertFalse(settings.allowCellularDownload, "Wi-Fi first")
        settings.allowCellularDownload = true
        XCTAssertTrue(CleanupTaggerSettings(defaults: defaults).allowCellularDownload, "the opt-in is kept")

        XCTAssertTrue(CleanupV3ModelStore.mayDownload(allowsCellular: true, simulatedCellular: true, unmetered: false))
        XCTAssertTrue(CleanupV3ModelStore.mayDownload(allowsCellular: true, simulatedCellular: false, unmetered: false))
        XCTAssertTrue(CleanupV3ModelStore.mayDownload(allowsCellular: false, simulatedCellular: false, unmetered: true))
        XCTAssertFalse(CleanupV3ModelStore.mayDownload(allowsCellular: false, simulatedCellular: false, unmetered: false))
        XCTAssertFalse(CleanupV3ModelStore.mayDownload(allowsCellular: false, simulatedCellular: true, unmetered: true))
    }
}

@MainActor
private final class StubV3Capture: ActiveAudioCapture {
    let url: URL
    var isRecording = true
    var currentTime: TimeInterval = 1.0

    init(url: URL) {
        self.url = url
        FileManager.default.createFile(atPath: url.path, contents: Data("wav".utf8))
    }

    func normalizedPowerLevel() -> Float { 0.4 }
    func stop() { isRecording = false }
}

@MainActor
private final class StubV3AudioManager: AudioManaging {
    var isKeepaliveRunning = false
    var onSystemEvent: ((AudioSystemEvent) -> Void)?
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)?

    func requestPermission() async -> Bool { true }
    func startKeepalive() throws { isKeepaliveRunning = true }
    func stopKeepalive() { isKeepaliveRunning = false }
    func deactivateSession() { isKeepaliveRunning = false }

    func beginCapture(
        at url: URL,
        maxDuration _: TimeInterval,
        microphone _: MicrophoneChoice
    ) throws -> any ActiveAudioCapture {
        StubV3Capture(url: url)
    }
}

private actor StubV3Transcriber: LocalTranscribing {
    nonisolated let engine: DictationEngine = .parakeetV2
    let languageName = "English"
    let output: String

    init(output: String) {
        self.output = output
    }

    func prepare(progressHandler _: @escaping @Sendable (ModelPreparationProgress) -> Void) async throws {}
    func transcribe(_: URL) async throws -> String { output }
}