import Foundation

/// The single derivation of whether and how the keyboard uses Parakeet, shared by:
/// - `KeyboardParakeet.choice()` (which model the keyboard loads and transcribes with)
/// - `KeyboardParakeetDownload.hold` (whether Hex auto-downloads Parakeet V2 for the keyboard)
/// - `FullKeyboardView.offerModelNotice` (whether the keyboard shows the download notice)
nonisolated enum KeyboardParakeetPlan: Equatable, Sendable {
    enum Model: Equatable, Sendable {
        case parakeetV2
        case parakeetUltra

        var isMultilingual: Bool { self == .parakeetUltra }
    }

    /// Switch is off or this iPhone lacks the physical memory (`fitsDevice == false`).
    case off
    /// Two-language dictation is on; Parakeet does not take the keyboard's dictation.
    case twoLanguage
    /// Multilingual Parakeet takes this language.
    /// `fitsKeyboardLimit` is false only when the keyboard measured a limit below `requiredLimit`.
    case multilingual(language: String, downloaded: Bool, fitsKeyboardLimit: Bool)
    /// Dictation language is not English (and not taken by Multilingual Parakeet).
    case notEnglish
    /// English dictation, switch on and iPhone fits, but the keyboard hasn't measured its
    /// memory limit on this iPhone yet.
    case unmeasured(language: String, v2Downloaded: Bool)
    /// English dictation, switch on and iPhone fits, but the keyboard's measured memory limit
    /// is below `KeyboardParakeetBudget.requiredLimit`.
    case tooSmall
    /// English dictation, keyboard fits, waiting for Parakeet V2 to finish downloading.
    case awaitingV2Download(language: String)
    /// As `awaitingV2Download`, with the multilingual model still here from before English was
    /// picked: it keeps dictating English until V2 is ready (Settings › Dictation › Model keeps
    /// the model picked before until the new one has loaded once).
    case awaitingV2DownloadUsingUltra(language: String)
    /// English dictation, keyboard fits, Parakeet V2 is complete in the App Group.
    case readyV2(language: String)

    static func resolve(
        isEnabled: Bool,
        fitsDevice: Bool,
        twoLanguageEnabled: Bool,
        multilingualLanguage: String?,
        wantedLanguage: String?,
        keyboardLimit: Int?,
        v2Downloaded: Bool,
        ultraDownloaded: Bool
    ) -> KeyboardParakeetPlan {
        guard isEnabled, fitsDevice else { return .off }
        // Multilingual Parakeet hears its languages mixed within a sentence, and the app
        // already prefers it over Two-language dictation: the keyboard does too, so turning
        // Two-language on never moves German off it onto an English-only Apple Speech reading.
        if twoLanguageEnabled, multilingualLanguage == nil { return .twoLanguage }
        let fitsLimit = keyboardLimit.map { $0 >= KeyboardParakeetBudget.requiredLimit } ?? true
        if let multilingualLanguage {
            // Until the multilingual model is here, English's, if it still is, keeps dictating
            // English (it goes only once the multilingual one has loaded once).
            if !ultraDownloaded, v2Downloaded, SpeechLanguagePicker.isEnglish(multilingualLanguage),
               let keyboardLimit, keyboardLimit >= KeyboardParakeetBudget.requiredLimit {
                return .readyV2(language: multilingualLanguage)
            }
            return .multilingual(
                language: multilingualLanguage,
                downloaded: ultraDownloaded,
                fitsKeyboardLimit: fitsLimit
            )
        }
        guard let wantedLanguage, SpeechLanguagePicker.isEnglish(wantedLanguage) else {
            return .notEnglish
        }
        guard let keyboardLimit else {
            return .unmeasured(language: wantedLanguage, v2Downloaded: v2Downloaded)
        }
        guard keyboardLimit >= KeyboardParakeetBudget.requiredLimit else {
            return .tooSmall
        }
        if v2Downloaded { return .readyV2(language: wantedLanguage) }
        return ultraDownloaded
            ? .awaitingV2DownloadUsingUltra(language: wantedLanguage)
            : .awaitingV2Download(language: wantedLanguage)
    }

    static func current(
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults,
        preferred: [String] = Locale.preferredLanguages,
        physicalMemory: UInt64 = ProcessInfo.processInfo.physicalMemory,
        v2Downloaded: Bool = SpeechModelStore.isComplete(SpeechModelStore.parakeetV2),
        ultraDownloaded: Bool = SpeechModelStore.isComplete(SpeechModelStore.availableParakeetUltra)
    ) -> KeyboardParakeetPlan {
        let parakeet = KeyboardParakeetSettings(defaults: defaults)
        let languages = LanguageSettings(defaults: defaults)
        let wanted = languages.wantedDictationLanguage(preferred: preferred)
        let multilingual = MultilingualParakeetSettings(defaults: defaults).language(
            set: languages.dictationLanguage,
            keyboard: languages.keyboardDictationLanguage(preferred: preferred),
            preferred: preferred,
            physicalMemory: physicalMemory
        )
        return resolve(
            isEnabled: parakeet.isEnabled,
            fitsDevice: KeyboardParakeetSettings.fits(physicalMemory: physicalMemory),
            twoLanguageEnabled: TwoLanguageDictationSettings(defaults: defaults).isEnabled,
            multilingualLanguage: multilingual,
            wantedLanguage: wanted,
            keyboardLimit: parakeet.keyboardLimit,
            v2Downloaded: v2Downloaded,
            ultraDownloaded: ultraDownloaded
        )
    }

    /// Which model and language the keyboard itself should load/transcribe with, or nil for Apple Speech.
    var modelChoice: (model: Model, language: String)? {
        switch self {
        case .multilingual(let language, downloaded: true, fitsKeyboardLimit: true):
            (.parakeetUltra, language)
        case .readyV2(let language):
            (.parakeetV2, language)
        case .awaitingV2DownloadUsingUltra(let language):
            (.parakeetUltra, language)
        case .unmeasured(let language, v2Downloaded: true):
            // Before a limit is measured (e.g. simulator where available == 0), allow V2 if complete;
            // on device warmUp records the real limit before checking choice().
            (.parakeetV2, language)
        case .off, .twoLanguage, .multilingual, .notEnglish, .unmeasured, .tooSmall, .awaitingV2Download:
            nil
        }
    }

    /// Whether the keyboard should show its "New speech model" download notice.
    var awaitsV2Download: Bool {
        switch self {
        case .awaitingV2Download, .awaitingV2DownloadUsingUltra: true
        default: false
        }
    }
}
