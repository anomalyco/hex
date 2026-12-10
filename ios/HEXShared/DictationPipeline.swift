import Foundation

/// Settings › Dictation › Lowercase, in the shared App Group. Off by default.
nonisolated struct DictationLowercaseSettings {
    private enum Key {
        static let enabled = "settings.dictationLowercase"
    }

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    /// Everything dictation writes is lowercased after its style, custom vocabulary included,
    /// as desktop's Lowercase step does (`str::to_lowercase` on the final text).
    var isEnabled: Bool {
        get { defaults?.bool(forKey: Key.enabled) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.enabled) }
    }
}

/// Settings › Dictation › End with a period, in the shared App Group so in-keyboard dictation
/// reads it too. On by default. Off, no line ends with a full stop, though "?" and "!" stay
/// (`TranscriptFormatter.format(_:style:language:lists:endsWithPeriod:)`).
nonisolated struct DictationPeriodSettings {
    static let enabledKey = "settings.dictationEndWithPeriod"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.object(forKey: Self.enabledKey) as? Bool ?? true }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }
}

/// Labs › Hinglish (Hindi in Latin letters), in the shared App Group so in-keyboard
/// dictation reads it too. Off by default. While it is on, Hindi dictation is written in Latin
/// letters (`HinglishRomanizer`) and Hindi is called Hinglish in the language menus.
nonisolated struct HinglishSettings {
    static let enabledKey = "experiments.hinglish"
    static let launchArgument = "--experiment-hinglish"
    /// Hindi's name in the Hex key's language menu and Settings › Dictation language while on.
    static let languageName = "Hinglish"
    /// The language it is for: Apple Speech's Hindi, also what the keyboard offers to switch to.
    static let language = "hi-IN"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// "Hinglish" for Hindi while the experiment is on; nil for other languages, or while off.
    func name(for language: String) -> String? {
        isEnabled && Self.isHindi(language) ? Self.languageName : nil
    }

    static func isHindi(_ language: String?) -> Bool {
        guard let language else { return false }
        return Locale(identifier: language).language.languageCode?.identifier == "hi"
    }

    /// Simulator scenes pass `--experiment-hinglish` to turn the experiment on.
    func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments) {
        if arguments.contains(Self.launchArgument) {
            isEnabled = true
        }
    }
}

/// Labs › Greeklish (Greek in Latin letters), in the shared App Group so in-keyboard
/// dictation reads it too. Off by default. While it is on, Greek dictation is written in Latin
/// letters (`GreeklishRomanizer`) and Greek is called Greeklish in the language menus.
nonisolated struct GreeklishSettings {
    static let enabledKey = "experiments.greeklish"
    static let launchArgument = "--experiment-greeklish"
    /// Greek's name in the Hex key's language menu and Settings › Dictation language while on.
    static let languageName = "Greeklish"
    /// The language it is for: Apple Speech's Greek, also what the keyboard offers to switch to.
    static let language = "el-GR"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// "Greeklish" for Greek while the experiment is on; nil for other languages, or while off.
    func name(for language: String) -> String? {
        isEnabled && Self.isGreek(language) ? Self.languageName : nil
    }

    static func isGreek(_ language: String?) -> Bool {
        guard let language else { return false }
        return Locale(identifier: language).language.languageCode?.identifier == "el"
    }

    /// Simulator scenes pass `--experiment-greeklish` to turn the experiment on.
    func applyLaunchArguments(_ arguments: [String] = ProcessInfo.processInfo.arguments) {
        if arguments.contains(Self.launchArgument) {
            isEnabled = true
        }
    }
}

/// The steps between the speech model and the text Hex inserts, the same wherever Hex
/// dictates: `DictationController` (the app, the keyboard's warm session and cold start, the
/// Action Button, Control Center and Siri) and in-keyboard dictation
/// (`KeyboardLocalDictation`), so a style and Lowercase apply on every path.
///
/// In order: Hinglish (Hindi in Latin letters, while that experiment is on) or Greeklish
/// (Greek in Latin letters, while that one is on), Word replacements, learned fixes, custom vocabulary,
/// deterministic spoken symbols, counts, and Numbers as digits, Clean up what I say
/// (`SpokenCleanupRules` for Spanish/German/Norwegian everywhere, and `CleanupTaggerV3` via
/// `cleanupOverride` in the host app), `refine` (Clean up with Apple Intelligence, only in the app),
/// translation, the style (`TranscriptFormatter`, with Format lists' `SpokenLists` and Spoken
/// punctuation's `SpokenPunctuation` inside it), the spellings again, Lowercase, then French spacing
/// (`FrenchSpacing`, in every style but Verbatim). Every step run in `HEXKeyboard` is deterministic
/// string processing with no cleanup model in memory.
nonisolated struct DictationPipeline: Sendable {
    var style: DictationStyle
    /// The dictation language (BCP 47).
    var language: String
    /// Custom vocabulary's terms; empty while it is off.
    var vocabulary: [String] = []
    /// Learn how I type's dictation fixes; empty while it is off.
    var corrections: [DictationCorrection] = []
    /// Word replacements, before the learned fixes; empty while Custom vocabulary is off.
    var replacements: [DictationCorrection] = []
    var lowercase = false
    /// Settings › Dictation › Format lists (`SpokenLists`), inside the style.
    var formatLists = false
    /// Settings › Dictation › Spoken punctuation (`SpokenPunctuation`), inside the style.
    var spokenPunctuation = false
    /// Settings › Dictation › Numbers as digits (`SpokenNumbers`), before cleanup tagging,
    /// in every style but Verbatim.
    var numbersAsDigits = false
    /// Settings › Dictation › Clean up what I say (`CleanupTaggerSettings`).
    var cleanupTagger = true
    /// Labs › Hinglish: Hindi is written in Latin letters before every other step, so
    /// learned fixes, vocabulary and the style see the Latin words.
    var hinglish = false
    /// Labs › Greeklish: Greek is written in Latin letters there too.
    var greeklish = false
    /// Settings › Dictation › End with a period; off, no line ends with a full stop.
    var endsWithPeriod = true
    /// Translate what I say's translator; nil is Apple's. Tests stand in for it.
    var translationEngine: TranslationEngine?
    /// The iPhone's region locale (`Locale.current`), whose currency decides whether
    /// engine-written pound amounts ("£30") become words ("30 pounds").
    var locale: Locale = .current

    /// Snapshot of processing preferences captured once when a dictation starts, shared by
    /// `DictationController` and `KeyboardLocalDictation` so neither path re-reads defaults mid-flight.
    struct Preferences: Equatable, Sendable {
        var style: DictationStyle
        var vocabulary: [String] = []
        var corrections: [DictationCorrection] = []
        var replacements: [DictationCorrection] = []
        var lowercase = false
        var formatLists = false
        var spokenPunctuation = false
        var numbersAsDigits = false
        var cleanupTagger = true
        var hinglish = false
        var greeklish = false
        var endsWithPeriod = true

        /// Custom vocabulary plus the learned fixes' meant words, for speech recognition hints.
        var recognitionHints: [String] {
            DictationCorrections.recognitionHints(vocabulary: vocabulary, corrections: corrections)
        }

        static func current(
            style: DictationStyle,
            vocabulary: CustomVocabularySettings = CustomVocabularySettings(),
            corrections: [DictationCorrection] = [],
            replacements: WordReplacementsSettings = WordReplacementsSettings(),
            lowercase: DictationLowercaseSettings = DictationLowercaseSettings(),
            lists: DictationListSettings = DictationListSettings(),
            punctuation: DictationPunctuationSettings = DictationPunctuationSettings(),
            numbers: DictationNumberSettings = DictationNumberSettings(),
            cleanupTagger: CleanupTaggerSettings = CleanupTaggerSettings(),
            hinglish: HinglishSettings = HinglishSettings(),
            greeklish: GreeklishSettings = GreeklishSettings(),
            period: DictationPeriodSettings = DictationPeriodSettings()
        ) -> Preferences {
            Preferences(
                style: style,
                vocabulary: vocabulary.activeTerms,
                corrections: corrections,
                replacements: replacements.activeCorrections,
                lowercase: lowercase.isEnabled,
                formatLists: lists.isEnabled,
                spokenPunctuation: punctuation.isEnabled,
                numbersAsDigits: numbers.isEnabled,
                cleanupTagger: cleanupTagger.isEnabled,
                hinglish: hinglish.isEnabled,
                greeklish: greeklish.isEnabled,
                endsWithPeriod: period.isEnabled
            )
        }
    }

    init(
        style: DictationStyle,
        language: String,
        vocabulary: [String] = [],
        corrections: [DictationCorrection] = [],
        replacements: [DictationCorrection] = [],
        lowercase: Bool = false,
        formatLists: Bool = false,
        spokenPunctuation: Bool = false,
        numbersAsDigits: Bool = false,
        cleanupTagger: Bool = CleanupTaggerSettings().isEnabled,
        hinglish: Bool = false,
        greeklish: Bool = false,
        endsWithPeriod: Bool = true,
        translationEngine: TranslationEngine? = nil,
        locale: Locale = .current
    ) {
        self.style = style
        self.language = language
        self.vocabulary = vocabulary
        self.corrections = corrections
        self.replacements = replacements
        self.lowercase = lowercase
        self.formatLists = formatLists
        self.spokenPunctuation = spokenPunctuation
        self.numbersAsDigits = numbersAsDigits
        self.cleanupTagger = cleanupTagger
        self.hinglish = hinglish
        self.greeklish = greeklish
        self.endsWithPeriod = endsWithPeriod
        self.translationEngine = translationEngine
        self.locale = locale
    }

    init(
        preferences: Preferences,
        language: String,
        translationEngine: TranslationEngine? = nil,
        locale: Locale = .current
    ) {
        self.init(
            style: preferences.style,
            language: language,
            vocabulary: preferences.vocabulary,
            corrections: preferences.corrections,
            replacements: preferences.replacements,
            lowercase: preferences.lowercase,
            formatLists: preferences.formatLists,
            spokenPunctuation: preferences.spokenPunctuation,
            numbersAsDigits: preferences.numbersAsDigits,
            cleanupTagger: preferences.cleanupTagger,
            hinglish: preferences.hinglish,
            greeklish: preferences.greeklish,
            endsWithPeriod: preferences.endsWithPeriod,
            translationEngine: translationEngine,
            locale: locale
        )
    }

    /// Each step's text, for Record typing logs.
    struct Stages: Equatable, Sendable {
        /// What the speech model heard, in Latin letters for Hinglish or Greeklish: what
        /// learning compares the inserted text with.
        var heard: String
        /// After Word replacements and learned fixes.
        var fixed: String
        /// After custom vocabulary.
        var spelled: String
        /// After Clean up what I say.
        var tagged: String
        /// After `refine`.
        var cleaned: String
        var translated: String?
        /// Why it went in as spoken while Translate what I say was on.
        var translationFailure: TranslationFailure?
        /// What Hex inserts.
        var formatted: String
    }

    /// `translationSource` is the dictation language as Apple Speech names it; nil reads
    /// `language`.
    @MainActor
    func run(
        _ spoken: String,
        translationSource: Locale.Language? = nil,
        cleanupOverride: ((String) async -> String?)? = nil,
        refine: ((String) async -> String)? = nil
    ) async -> Stages {
        let translation = DictationTranslationSettings()
        let romanizesHindi = hinglish && HinglishSettings.isHindi(language)
        let romanizesGreek = greeklish && GreeklishSettings.isGreek(language)
        // Apple translates Hindi from Devanagari and Greek from Greek letters, not the
        // experiments' Latin: a dictation that may go into another language keeps its script,
        // romanized only if it goes in as spoken.
        let translatesLatin = (romanizesHindi && translation.isEnabled
            && !HinglishSettings.isHindi(translation.targetLanguage))
            || (romanizesGreek && translation.isEnabled
                && !GreeklishSettings.isGreek(translation.targetLanguage))
        let heard = romanizesHindi ? HinglishRomanizer.romanize(spoken)
            : romanizesGreek ? GreeklishRomanizer.romanize(spoken)
            : spoken
        // Word replacements never touch a dictation that is translated: while Translate what I
        // say would translate this one they wait, and apply only if it goes in as spoken. A Word
        // replacement wins over a learned fix with the same heard words.
        let source = translationSource ?? Locale(identifier: language).language
        let mayTranslate = translation.isEnabled
            && source.languageCode != Locale.Language(identifier: translation.targetLanguage).languageCode
        let replacements = mayTranslate ? [] : self.replacements
        let replacedKeys = Set(replacements.map { DictationText.phraseKey($0.heard) })
        let replaced = DictationCorrections.apply(
            replacements,
            to: translatesLatin ? spoken : heard,
            maxWords: WordReplacementsSettings.maxWords
        )
        let fixed = DictationCorrections.apply(
            corrections.filter { !replacedKeys.contains(DictationText.phraseKey($0.heard)) },
            to: replaced
        )
        let spelled = SoundAlikeSpelling.apply(vocabulary, to: VocabularySpelling.apply(vocabulary, to: fixed), language: language)
        let protectedTerms = DictationCorrections.recognitionHints(vocabulary: vocabulary, corrections: corrections)
            + vocabulary.filter { $0.contains("£") }
            + corrections.map(\.meant).filter { $0.contains("£") }
            + replacements.map(\.meant)
        let tagged: String
        if style == .verbatim || spelled.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            tagged = spelled
        } else {
            let counted = SpokenCleanupRules.spokenCounts(
                in: SpokenCleanupRules.spokenSymbols(in: spelled, language: language),
                language: language
            )
            let deterministic = numbersAsDigits
                ? SpokenNumbers.digits(
                    in: counted,
                    language: language,
                    protectedTerms: protectedTerms,
                    locale: locale
                )
                : counted
            if !cleanupTagger {
                tagged = deterministic
            } else if !SpeechLanguagePicker.isEnglish(language) {
                tagged = SpokenCleanupRules.clean(deterministic, language: language)
            } else if let cleanupOverride, let overridden = await cleanupOverride(deterministic) {
                tagged = numbersAsDigits
                    ? SpokenNumbers.pounds(
                        in: overridden,
                        language: language,
                        protectedTerms: protectedTerms,
                        locale: locale
                    )
                    : overridden
            } else {
                tagged = deterministic
            }
        }
        let refined = await refine?(tagged) ?? tagged
        let outcome = await DictationTranslator.translate(
            refined,
            source: source,
            settings: translation,
            engine: translationEngine
        )
        let translated = outcome.text
        let romanized = translatesLatin && translated == nil
            ? (romanizesGreek ? GreeklishRomanizer.romanize(refined) : HinglishRomanizer.romanize(refined))
            : refined
        let cleaned = mayTranslate && translated == nil
            ? DictationCorrections.apply(self.replacements, to: romanized, maxWords: WordReplacementsSettings.maxWords)
            : romanized
        // A translation is formatted in the language it is now in.
        let formatLanguage = translated == nil ? language : translation.targetLanguage
        return Stages(
            heard: heard,
            fixed: fixed,
            spelled: spelled,
            tagged: tagged,
            cleaned: cleaned,
            translated: translated,
            translationFailure: outcome.failure,
            formatted: format(translated ?? cleaned, language: formatLanguage)
        )
    }

    /// `text` in the style, then the vocabulary's and learned fixes' spellings again (a style
    /// can lowercase a term or capitalize a sentence start: "iPhone" -> "IPhone"), then
    /// Lowercase, with Unicode's context-aware mapping, so a word-final Σ becomes ς ("ΟΔΟΣ" ->
    /// "οδος"), where Swift's `lowercased()` always gives σ, then, in French, the spaces before
    /// `? ! ; :` and inside `« »` that the styles take out (`FrenchSpacing`; Verbatim keeps the
    /// model's).
    func format(_ text: String, language: String?) -> String {
        let styled = TranscriptFormatter.format(
            text,
            style: style,
            language: language,
            lists: formatLists,
            punctuation: spokenPunctuation,
            endsWithPeriod: endsWithPeriod
        )
        let spelled = VocabularySpelling.apply(vocabulary + DictationCorrections.spellings(corrections), to: styled)
        let cased = lowercase ? spelled.lowercased(with: nil) : spelled
        return style == .verbatim ? cased : FrenchSpacing.apply(cased, language: language)
    }
}
