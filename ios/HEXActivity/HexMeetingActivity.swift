import ActivityKit
import AppIntents
import Foundation

/// The Live Activity of a meeting being recorded (Labs › Meetings).
nonisolated struct HexMeetingActivityAttributes: ActivityAttributes {
    nonisolated struct ContentState: Codable, Hashable, Sendable {
        static let maxTitleLength = 120
        /// When the clock would have started without its pauses; nil while paused.
        var runningSince: Date?
        /// What the clock says while it stands still.
        var elapsed: TimeInterval
        var title: String
        /// How loud the last minute was, 0...255 for every second of it, the oldest first.
        var levels: [UInt8] = []

        init(runningSince: Date?, elapsed: TimeInterval, title: String, levels: [UInt8] = []) {
            self.runningSince = runningSince
            self.elapsed = elapsed
            self.title = String(title.prefix(Self.maxTitleLength))
            self.levels = levels
        }
    }

    /// Opens the meeting in Hex.
    static let url = URL(string: "hex-dictation://meeting")!
}

nonisolated enum HexMeetingCommand: Sendable {
    case pause, stop
}

/// Carries the activity's buttons to the app's `MeetingsController`.
actor HexMeetingCommandBus {
    static let shared = HexMeetingCommandBus()

    private var handler: (@MainActor @Sendable (HexMeetingCommand) async -> Void)?

    func register(_ handler: @escaping @MainActor @Sendable (HexMeetingCommand) async -> Void) {
        self.handler = handler
    }

    func dispatch(_ command: HexMeetingCommand) async {
        await handler?(command)
    }
}

nonisolated struct PauseHexMeetingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Pause meeting"
    static let isDiscoverable = false

    init() {}

    func perform() async throws -> some IntentResult {
        await HexMeetingCommandBus.shared.dispatch(.pause)
        return .result()
    }
}

nonisolated struct StopHexMeetingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop and transcribe"
    static let isDiscoverable = false

    init() {}

    func perform() async throws -> some IntentResult {
        await HexMeetingCommandBus.shared.dispatch(.stop)
        return .result()
    }
}
