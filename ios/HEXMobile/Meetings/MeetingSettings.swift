import Foundation

/// Labs › Meetings and what its settings page holds, in the App Group with the other Labs
/// switches. Meetings is off until turned on.
nonisolated struct MeetingSettings {
    static let enabledKey = "experiments.meetings"
    static let launchArgument = "--experiment-meetings"
    static let autoLabelKey = "meetings.autoLabel"
    static let keepAudioKey = "meetings.keepAudio"
    static let syncAudioKey = "meetings.sync.audio"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// Label speakers once a transcript is done, when the model is on the iPhone.
    var labelsAutomatically: Bool {
        get { defaults?.object(forKey: Self.autoLabelKey) as? Bool ?? true }
        nonmutating set { defaults?.set(newValue, forKey: Self.autoLabelKey) }
    }

    /// On keeps the recording after its transcript, so speakers can be labelled again.
    var keepsAudio: Bool {
        get { defaults?.object(forKey: Self.keepAudioKey) as? Bool ?? true }
        nonmutating set { defaults?.set(newValue, forKey: Self.keepAudioKey) }
    }

    var syncsAudio: Bool {
        get { defaults?.bool(forKey: Self.syncAudioKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.syncAudioKey) }
    }

    /// Simulator scenes pass `--experiment-meetings` to turn the experiment on.
    func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments) {
        if arguments.contains(Self.launchArgument) { isEnabled = true }
    }
}
