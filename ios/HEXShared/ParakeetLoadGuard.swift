import Foundation

/// Notes a speech-model load that ended with the process itself. iOS ends an app or keyboard
/// extension that passes its memory limit while Core ML compiles a model, and a launch that
/// loaded it again at once would end the same way every time. After two interrupted loads in
/// a row (or a load that found too little memory), the model is set aside for a day and only
/// for this build, so Hex picks another engine instead.
nonisolated struct ParakeetLoadGuard {
    static let message = String(localized: "Hex closed while loading the speech model. Close other apps, then tap Set up.")
    /// How long a set-aside load stays set aside.
    static let setAsideDuration: TimeInterval = 24 * 60 * 60

    private let loadingKey: String
    private let interruptionsKey: String
    private let setAsideAtKey: String
    private let setAsideBuildKey: String
    /// The lasting flag older builds kept; read only to forget it.
    private let legacyInterruptedKey: String
    private let defaults: UserDefaults
    private let build: String
    private let now: () -> Date

    /// `model` names the keys: "parakeet" for V2, "parakeetUltra" for Ultra,
    /// "cohereNano" for the app's 14-language model, "keyboardCohereNano" for the keyboard's.
    init(
        model: String = "parakeet",
        defaults: UserDefaults = .standard,
        build: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "",
        now: @escaping () -> Date = Date.init
    ) {
        loadingKey = "\(model).loadStartedAt"
        interruptionsKey = "\(model).loadInterruptions"
        setAsideAtKey = "\(model).setAsideAt"
        setAsideBuildKey = "\(model).setAsideBuild"
        legacyInterruptedKey = "\(model).loadInterrupted"
        self.defaults = defaults
        self.build = build
        self.now = now
    }

    /// Once per launch: a load still marked as running belonged to a process that ended.
    /// The second in a row sets the model aside.
    func noteLaunch() {
        if defaults.object(forKey: legacyInterruptedKey) != nil {
            // An older build's lasting flag: the load gets another try.
            defaults.removeObject(forKey: legacyInterruptedKey)
        }
        guard defaults.object(forKey: loadingKey) != nil else { return }
        defaults.removeObject(forKey: loadingKey)
        let interruptions = defaults.integer(forKey: interruptionsKey) + 1
        defaults.set(interruptions, forKey: interruptionsKey)
        if interruptions >= 2 {
            setAside()
        }
    }

    /// Set aside now: two loads in a row ended the process, or one found too little memory,
    /// within the last day and on this build.
    var lastLoadWasInterrupted: Bool {
        guard let at = defaults.object(forKey: setAsideAtKey) as? Double,
              defaults.string(forKey: setAsideBuildKey) == build else { return false }
        return now().timeIntervalSince1970 - at < Self.setAsideDuration
    }

    func begin() {
        defaults.set(now().timeIntervalSince1970, forKey: loadingKey)
    }

    /// Too little memory left to load: set aside for a day so Hex picks another engine.
    func setAside() {
        defaults.set(now().timeIntervalSince1970, forKey: setAsideAtKey)
        defaults.set(build, forKey: setAsideBuildKey)
    }

    /// A load that returned, loaded or not; only a loaded one clears what came before.
    func end(loaded: Bool) {
        defaults.removeObject(forKey: loadingKey)
        if loaded {
            forget()
        }
    }

    /// Forgets interrupted loads, for a person who asks to try again.
    func forget() {
        for key in [loadingKey, interruptionsKey, setAsideAtKey, setAsideBuildKey, legacyInterruptedKey] {
            defaults.removeObject(forKey: key)
        }
    }
}
