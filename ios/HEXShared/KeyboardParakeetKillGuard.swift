import Foundation

/// The keyboard's record of Parakeet loads and transcriptions that ended with its process.
/// iOS ends a keyboard that passes its memory limit and shows the system keyboard instead. The
/// keyboard set a model aside only in memory (`KeyboardParakeet.setAside`), so the next keyboard
/// process loaded the same model again and could end the same way each time it opened. Each model
/// keeps a `ParakeetLoadGuard` in the App Group: after two loads or transcriptions in a row ended
/// the keyboard, that model is set aside for a day on this build, the keyboard dictates with
/// Apple's speech recognition and says `.loadFailed`, and Settings' Try again (`purgesCompiled`)
/// forgets the record.
nonisolated enum KeyboardParakeetKillGuard {
    static func model(multilingual: Bool) -> String {
        multilingual ? "keyboardParakeetUltra" : "keyboardParakeet"
    }

    static func loads(
        multilingual: Bool,
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults,
        build: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "",
        now: @escaping () -> Date = Date.init
    ) -> ParakeetLoadGuard {
        ParakeetLoadGuard(model: model(multilingual: multilingual), defaults: defaults ?? .standard, build: build, now: now)
    }

    /// Once per keyboard process: counts a load or transcription the last process left running.
    static func noteLaunch(
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults,
        build: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? ""
    ) {
        for multilingual in [false, true] {
            loads(multilingual: multilingual, defaults: defaults, build: build).noteLaunch()
        }
    }

    /// Whether the keyboard keeps this model out: it ended the keyboard twice in a row.
    static func isSetAside(
        multilingual: Bool,
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults,
        build: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "",
        now: @escaping () -> Date = Date.init
    ) -> Bool {
        loads(multilingual: multilingual, defaults: defaults, build: build, now: now).lastLoadWasInterrupted
    }

    /// Settings' Try again: both models get another try.
    static func forget(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        for multilingual in [false, true] {
            loads(multilingual: multilingual, defaults: defaults).forget()
        }
    }
}
