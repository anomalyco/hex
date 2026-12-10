import FluidAudio
import Foundation

/// Live words from the speech model in keyboard (Settings › Labs › Live words from the speech
/// model): the capture's chunks are resampled to 16 kHz and kept, and about once a second the
/// loaded Parakeet reads the whole recording so far again (`KeyboardParakeet.preview`). Each read
/// replaces the words on screen, its last words the tentative tail. One `BatchWindowReuseContext`
/// per recording, so past one 15 s window only the windows whose audio changed are decoded again.
/// Only for the preview: the dictation's own text still comes from the recording once it stops
/// (`KeyboardTranscription`), which waits for a read still running.
@MainActor
final class ParakeetLiveTranscriber: LiveTranscriptSource {
    var onUpdate: ((LiveTranscript) -> Void)?
    var onFailure: ((String) -> Void)?

    private let resampler: StreamingAudioResampler
    private let reuse = BatchWindowReuseContext()
    private let log: (String) -> Void
    private var samples: [Float] = []
    private var lastReadAt = 0
    private var reading: Task<Void, Never>?
    private var missed = 0
    private var reads = 0
    private var stopped = false

    init?(sampleRate: Double, log: @escaping (String) -> Void) {
        guard let resampler = try? StreamingAudioResampler(inputSampleRate: sampleRate) else { return nil }
        self.resampler = resampler
        self.log = log
        samples.reserveCapacity(Int(ParakeetLiveWords.sampleRate) * 20)
    }

    func append(_ pcm: Data) {
        guard !stopped, !pcm.isEmpty else { return }
        // Past the model's longest clip the dictation's text is Apple's: the words stay as they are.
        guard Double(samples.count) / ParakeetLiveWords.sampleRate <= KeyboardParakeetBudget.longestAudio else { return }
        do {
            try resampler.append(pcm16: pcm) { chunk in
                samples.append(contentsOf: chunk.lazy.map { Float($0) / 32_768 })
            }
        } catch {
            fail("resampling failed: \(error)")
            return
        }
        readIfDue()
    }

    func stop() {
        guard !stopped else { return }
        stopped = true
        onUpdate = nil
        // A read in flight finishes on its own; `KeyboardParakeet.transcribe` waits for it.
        reading = nil
        samples = []
        log("live: parakeet stopped after \(reads) reads")
    }

    private func readIfDue() {
        guard !stopped, ParakeetLiveWords.shouldRead(
            samples: samples.count, lastReadAt: lastReadAt, reading: reading != nil
        ) else { return }
        lastReadAt = samples.count
        let audio = samples
        let reuse = reuse
        reading = Task { [weak self] in
            let text = await KeyboardParakeet.shared.preview(audio, reuse: reuse)
            guard let self, !self.stopped else { return }
            self.reading = nil
            self.received(text)
            self.readIfDue()
        }
    }

    private func received(_ text: String?) {
        guard let text else {
            missed += 1
            if missed >= ParakeetLiveWords.patience {
                fail("\(missed) reads in a row couldn't run")
            }
            return
        }
        missed = 0
        reads += 1
        onUpdate?(ParakeetLiveWords.transcript(text))
    }

    private func fail(_ reason: String) {
        guard !stopped else { return }
        log("live: parakeet gave up: \(reason)")
        let failure = onFailure
        stop()
        failure?(reason)
    }
}
