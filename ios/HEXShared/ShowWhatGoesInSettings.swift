import Foundation

/// Labs › Show what goes in, in the shared App Group so in-keyboard dictation reads it too.
/// Off by default. While the preview shows words (`LiveDictationSettings`), the dictation's
/// text is not those words: the whole recording is read again once it stops, and the style,
/// clean-up, punctuation, numbers and, where it applies, a different speech model write the
/// text Hex inserts. So the keyboard keeps the preview up while it finishes, replaces its words
/// with that text the moment it is ready, and inserts it a moment later: the last words seen
/// are the words that land, instead of the provisional ones (`KeyboardLocalDictation`).
nonisolated struct ShowWhatGoesInSettings {
    static let enabledKey = "experiments.showWhatGoesIn"
    static let launchArgument = "--experiment-show-what-goes-in"
    /// How long the final text stays on screen before it goes in, in milliseconds.
    static let holdMilliseconds = 450

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// Simulator scenes pass `--experiment-show-what-goes-in` to turn the experiment on.
    func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments) {
        if arguments.contains(Self.launchArgument) {
            isEnabled = true
        }
    }

    /// Whether this dictation holds what it inserts for `holdMilliseconds` first: only with the
    /// experiment on, a preview that showed words for it (`previewShown`), text to insert, and a
    /// keyboard still in front to show it (a dictation that finished after the keyboard hid is
    /// held for its next visit, and one that was cut short goes in as before).
    static func holds(enabled: Bool, previewShown: Bool, text: String, interrupted: Bool) -> Bool {
        enabled && previewShown && !interrupted
            && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}
