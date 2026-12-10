import Foundation

/// Settings › Labs › Live words from the speech model, in the shared App Group so in-keyboard
/// dictation reads it too. Off by default. With it on, and the speech model in keyboard loaded
/// for the dictation (Parakeet), the words over the keys come from that model reading the whole
/// recording so far again about once a second (`ParakeetLiveTranscriber`), instead of Apple's
/// streaming recogniser hearing the audio a piece at a time. The preview then reads like the
/// text that goes in: the same model and the whole clip, so the first words aren't guessed from
/// their first fraction of a second and names come out as Parakeet writes them.
nonisolated struct ParakeetLiveWordsSettings {
    static let enabledKey = "experiments.parakeetLiveWords"
    static let launchArgument = "--experiment-parakeet-live-words"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// Simulator scenes pass `--experiment-parakeet-live-words` to turn the experiment on.
    func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments) {
        if arguments.contains(Self.launchArgument) {
            isEnabled = true
        }
    }
}

/// When the keyboard reads the recording again for live words, and how a read becomes the
/// preview's words.
nonisolated enum ParakeetLiveWords {
    /// The audio's rate, as the speech model takes it.
    static let sampleRate: Double = 16_000
    /// No read before this much audio: Parakeet needs about a second to say anything.
    static let firstReadSamples = 16_000
    /// A new read once this much more audio came in since the last one began.
    static let readEverySamples = 16_000
    /// The last words of each read may still change on the next one (the speaker hasn't
    /// finished them), so they show muted as the tentative tail.
    static let tentativeWords = 2
    /// Reads in a row that couldn't run (model gone, short of memory, another read running)
    /// before the live words give up and the keyboard records as without them.
    static let patience = 4

    /// Whether to start a read now: none running, enough audio, and a second more since the last
    /// one began (`lastReadAt`, in samples), never past the model's longest clip.
    static func shouldRead(samples: Int, lastReadAt: Int, reading: Bool) -> Bool {
        guard !reading, samples >= firstReadSamples else { return false }
        guard Double(samples) / sampleRate <= KeyboardParakeetBudget.longestAudio else { return false }
        return lastReadAt == 0 || samples - lastReadAt >= readEverySamples
    }

    /// One read of the whole clip so far as the preview's words: all but the last
    /// `tentativeWords` settled, those the tentative tail.
    static func transcript(_ text: String) -> LiveTranscript {
        let words = text.split(whereSeparator: \.isWhitespace)
        guard words.count > tentativeWords else {
            return LiveTranscript(settled: "", tentative: words.joined(separator: " "))
        }
        let cut = words.count - tentativeWords
        return LiveTranscript(
            settled: words[..<cut].joined(separator: " "),
            tentative: words[cut...].joined(separator: " ")
        )
    }
}
