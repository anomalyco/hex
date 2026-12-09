import Foundation

/// Settings › Dictation › Clean up what I say, stored in the shared App Group.
///
/// On by default: in the app (`HEXMobile`), English dictations run through the on-device
/// schema-3 `CleanupTaggerV3.1` model and pure safety kernel; in both the app and the keyboard
/// extension (`HEXKeyboard`), Spanish, German, and Norwegian run deterministic `SpokenCleanupRules`
/// without loading any Core ML model in the keyboard extension.
nonisolated struct CleanupTaggerSettings: Sendable {
    static let enabledKey = "experiments.cleanupTagger"
    static let cellularKey = "experiments.cleanupTagger.cellular"

    private let suiteName: String?
    private nonisolated(unsafe) let explicitDefaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.suiteName = nil
        self.explicitDefaults = defaults
    }

    init(suiteName: String?) {
        self.suiteName = suiteName
        self.explicitDefaults = nil
    }

    private var resolvedDefaults: UserDefaults? {
        if let suiteName {
            return KeyboardBridge.defaults(suiteName: suiteName)
        }
        return explicitDefaults
    }

    var isEnabled: Bool {
        get { resolvedDefaults?.object(forKey: Self.enabledKey) as? Bool ?? true }
        nonmutating set { resolvedDefaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// Whether the cleanup model may download on cellular. Off until Settings › Dictation ›
    /// Clean up what I say offers Download on cellular, and kept so a later download doesn't
    /// ask again; on Wi-Fi it downloads either way.
    var allowCellularDownload: Bool {
        get { resolvedDefaults?.object(forKey: Self.cellularKey) as? Bool ?? false }
        nonmutating set { resolvedDefaults?.set(newValue, forKey: Self.cellularKey) }
    }
}
