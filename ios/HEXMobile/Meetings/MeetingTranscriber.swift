import Foundation
import Speech

/// A transcript with the times of its words, for engines that have them. `words` is empty for
/// one that doesn't; Meetings then spreads the text over the audio it came from.
nonisolated struct TimedTranscript: Sendable {
    var text: String
    var words: [MeetingWord] = []
}

/// Cuts a recording into pieces the dictation engines take: at most `maxMS`, ending in the
/// quietest moment there is after `minMS`, so a cut falls between words.
nonisolated enum MeetingChunker {
    static let minMS: Int64 = 14_000
    /// Under every engine's limit: the 14-language model reads 35 s at a time.
    static let maxMS: Int64 = 28_000
    /// Quieter than this all the way through (about -62 dB) is an empty room.
    static let silence: Float = 0.0008

    struct Chunk: Equatable, Sendable {
        var startMS: Int64
        var endMS: Int64
        /// Where its first and last sound are.
        var voiced: ClosedRange<Int64>
    }

    /// `envelope`: loudness every `windowMS`. Silent pieces are left out.
    static func chunks(_ envelope: [Float], windowMS: Int64 = 100, totalMS: Int64) -> [Chunk] {
        var out: [Chunk] = []
        var start = 0
        let (low, high) = (Int(minMS / windowMS), Int(maxMS / windowMS))
        while start < envelope.count {
            var end = envelope.count
            if end - start > high {
                let candidates = (start + low) ..< (start + high - 1)
                // Three windows together: a pause, not the gap inside a word.
                end = candidates.min { a, b in quiet(envelope, a) < quiet(envelope, b) } ?? start + high
            }
            let loud = (start ..< end).filter { envelope[$0] >= silence }
            if let first = loud.first, let last = loud.last {
                let startMS = Int64(start) * windowMS
                let endMS = min(totalMS, Int64(end) * windowMS)
                if endMS > startMS {
                    let voicedStart = min(endMS, Int64(first) * windowMS)
                    out.append(Chunk(
                        startMS: startMS,
                        endMS: endMS,
                        voiced: voicedStart ... max(voicedStart, min(endMS, Int64(last + 1) * windowMS))
                    ))
                }
            }
            start = end
        }
        return out
    }

    private static func quiet(_ envelope: [Float], _ index: Int) -> Float {
        envelope[max(0, index - 1) ... min(envelope.count - 1, index + 1)].reduce(0, +)
    }
}

/// Reads a meeting's recording a piece at a time with one of Hex's dictation engines.
nonisolated struct MeetingTranscriber: Sendable {
    struct Output: Sendable {
        var words: [MeetingWord]
        var warnings: [String]
    }

    var transcribe: @Sendable (URL) async throws -> TimedTranscript

    func run(_ audio: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> Output {
        let samples = MeetingWAV.samples(at: audio)
        let totalMS = Int64(samples) * 1000 / Int64(MeetingWAV.sampleRate)
        let chunks = MeetingChunker.chunks(try MeetingWAV.envelope(audio), totalMS: totalMS)
        var output = Output(words: [], warnings: [])
        var firstError: Error?
        var heard = 0
        for chunk in chunks {
            try Task.checkCancellation()
            do {
                output.words += try await words(in: chunk, of: audio, samples: samples)
                heard += 1
            } catch is CancellationError {
                throw CancellationError()
            } catch where EmptyCapture.endsQuietly(error) {
                heard += 1
            } catch {
                // One stretch that won't transcribe doesn't cost the rest of the meeting.
                firstError = firstError ?? error
                output.warnings.append("transcription_skipped \(chunk.startMS)-\(chunk.endMS)")
            }
            progress(Double(chunk.endMS) / Double(max(1, totalMS)))
        }
        if heard == 0, let firstError { throw firstError }
        return output
    }

    private func words(in chunk: MeetingChunker.Chunk, of audio: URL, samples total: Int) async throws -> [MeetingWord] {
        let perMS = MeetingWAV.sampleRate / 1000
        let piece = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-meeting-\(UUID().uuidString)")
            .appendingPathExtension("wav")
        defer { try? FileManager.default.removeItem(at: piece) }
        let range = Int(chunk.startMS) * perMS ..< min(total, Int(chunk.endMS) * perMS)
        try MeetingWAV.write(MeetingWAV.read(audio, samples: range), to: piece)
        let result = try await transcribe(piece)
        try Task.checkCancellation()
        guard !result.words.isEmpty else {
            return MeetingWordTiming.spread(result.text, over: chunk.voiced)
        }
        let floorMS = max(0, chunk.startMS)
        let ceilMS = max(floorMS, chunk.endMS)
        func shifted(_ offset: Int64) -> Int64 {
            let (sum, overflow) = offset.addingReportingOverflow(floorMS)
            if overflow { return offset < 0 ? floorMS : ceilMS }
            return max(floorMS, min(ceilMS, sum))
        }
        return result.words.map { word in
            var word = word
            word.startMS = shifted(word.startMS)
            word.endMS = max(word.startMS, shifted(word.endMS))
            return word
        }
    }
}

/// The engine a meeting is read with: the one dictation uses, ready to go.
@MainActor
enum MeetingEngine {
    /// Dictation's own engine while it is ready, or once it is. When Hex can't get that one
    /// ready, Apple's on-device recognition.
    static func ready(
        _ dictation: DictationController,
        progress: @escaping @Sendable (ModelPreparationProgress) -> Void
    ) async throws -> any LocalTranscribing {
        while dictation.phase == .preparingModel {
            progress(dictation.modelPreparation)
            try await Task.sleep(for: .milliseconds(200))
        }
        if dictation.isModelReady { return dictation.transcriber }
        do {
            let engine = await DictationController.defaultTranscriber()
            try await engine.prepare(progressHandler: progress)
            return engine
        } catch let failure where !(failure is CancellationError) {
            guard #available(iOS 26.0, *), let language = await AppleSpeechTranscriber.preferredLanguage() else {
                throw failure
            }
            let engine = AppleSpeechTranscriber(language: language)
            try await engine.prepare(progressHandler: progress)
            return engine
        }
    }
}
