import Foundation

/// Short-lived App Group lease telling the keyboard extension a meeting holds the microphone.
/// Expires on its own so a crash in Hex can never lock in-keyboard dictation.
nonisolated enum MeetingMicrophoneLease {
    static let key = "meeting.microphoneLeaseUntil"
    static let defaultTTL: TimeInterval = 5

    static var message: String {
        String(localized: "A meeting is recording. Stop it to dictate.")
    }

    static func refresh(
        ttl: TimeInterval = defaultTTL,
        now: Date = Date(),
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults
    ) {
        defaults?.set(now.timeIntervalSince1970 + ttl, forKey: key)
    }

    static func clear(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        defaults?.removeObject(forKey: key)
    }

    static func isActive(
        now: Date = Date(),
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults
    ) -> Bool {
        guard let until = defaults?.object(forKey: key) as? Double, until.isFinite else { return false }
        return until > now.timeIntervalSince1970
    }
}
