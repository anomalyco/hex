import UIKit

@MainActor
extension KeyboardViewController {
    /// Apple Speech's languages are listed once per keyboard process.
    private static var didListDictationLanguages = false
    /// Apple's translation languages (minimal identifiers), listed once per keyboard process
    /// so the Hex key menu offers only targets Apple can translate into.
    private static var translationLanguages: [String]?
    private static var didListTranslationLanguages = false

    /// The dictation language's dictionary, for lowercasing a dictation that continues a
    /// sentence; nil (case kept) when the iPhone has no dictionary for it.
    func dictationWordCheck() -> ((String) -> Bool)? {
        let settings = LanguageSettings()
        let language = settings.resolvedDictationLanguage
            ?? settings.effectiveDictationLanguage
            ?? Locale.preferredLanguages.first
            ?? "en-US"
        guard TranscriptFormatter.lowercasesContinuations(in: language),
              let code = KeyboardLanguage.spellCheckLanguage(
                  forDictation: language,
                  available: UITextChecker.availableLanguages
              ) else { return nil }
        let checker = SystemTextChecker(language: code)
        return { checker.isWordValid($0) }
    }

    /// Settings › Dictation language, what Automatic picks, and the switch's choices, plus
    /// Translate what I say's target and paste switch, from the App Group (iOS 26, where
    /// dictation is Apple Speech).
    func syncLanguageState() {
        guard KeyboardLocalDictation.isSupported else { return }
        let settings = LanguageSettings()
        let explicit = settings.dictationLanguage
        let automatic = settings.keyboardDictationLanguage() ?? settings.automaticDictationLanguage
        let recent = settings.recentDictationLanguages
        let removed = settings.removedDictationLanguages
        let supported = settings.supportedDictationLanguages
        let translation = DictationTranslationSettings()
        let target = translation.isEnabled ? translation.targetLanguage : nil
        let translationLanguage: String? = if #available(iOS 26.0, *) { translation.targetLanguage } else { nil }
        let translationLanguages = Self.translationLanguages
        let hinglish = HinglishSettings().isEnabled
        let greeklish = GreeklishSettings().isEnabled
        let signature = [
            explicit ?? "", automatic ?? "", recent.joined(separator: ","), removed.joined(separator: ","),
            "\(supported.count)",
            target ?? "", "\(hinglish)", "\(greeklish)",
            translationLanguage ?? "", "\(translationLanguages?.count ?? -1)",
        ].joined(separator: "|")
        guard signature != languageSignature else { return }
        languageSignature = signature
        let choices = settings.keyboardLanguageChoices(hinglish: hinglish, greeklish: greeklish)
        let more = DictationLanguageSwitch.more(choices: choices, preferred: Locale.preferredLanguages, supported: supported)
        if viewModel.dictationLanguage != explicit { viewModel.dictationLanguage = explicit }
        if viewModel.automaticLanguage != automatic { viewModel.automaticLanguage = automatic }
        if viewModel.languageChoices != choices { viewModel.languageChoices = choices }
        if viewModel.moreLanguages != more { viewModel.moreLanguages = more }
        if viewModel.translationTarget != target { viewModel.translationTarget = target }
        if viewModel.translationLanguage != translationLanguage { viewModel.translationLanguage = translationLanguage }
        let targets = translationLanguage.map {
            DictationTranslationSettings.targetChoices(
                current: $0,
                dictation: choices,
                preferred: Locale.preferredLanguages,
                supported: translationLanguages
            )
        } ?? []
        if viewModel.translationTargetChoices != targets { viewModel.translationTargetChoices = targets }
        listTranslationLanguagesIfNeeded()
    }

    func listTranslationLanguagesIfNeeded() {
        guard #available(iOS 26.0, *), hasFullAccess, mayRunOptionalWork, !Self.didListTranslationLanguages else { return }
        Self.didListTranslationLanguages = true
        Task { [weak self] in
            Self.translationLanguages = await DictationTranslator.supportedTargets()
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
    }

    func listDictationLanguagesIfNeeded() {
        guard #available(iOS 26.0, *), hasFullAccess, !Self.didListDictationLanguages else { return }
        Self.didListDictationLanguages = true
        Task { [weak self] in
            _ = await AppleSpeechLanguages.options()
            _ = await AppleSpeechLanguages.automatic()
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
    }
}