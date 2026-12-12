import SwiftUI

/// Settings › Dictation › Model: the speech model the keyboard dictates with, English or
/// Multilingual. Multilingual is `MultilingualParakeetSettings` (the setting Experiments had),
/// so Hex's own dictation follows it too. English unless picked.
enum SpeechModelChoice: String, CaseIterable, Hashable {
    case english
    case multilingual

    static var current: SpeechModelChoice {
        MultilingualParakeetSettings().isEnabled ? .multilingual : .english
    }

    var label: String {
        switch self {
        case .english: String(localized: "Parakeet")
        case .multilingual: String(localized: "Parakeet Ultra")
        }
    }

    /// What the choice means, before anything downloads: its download, and Parakeet Ultra's
    /// languages (all 25 of `MultilingualParakeetSettings.languages` are European).
    @MainActor
    var detail: String {
        switch self {
        case .english:
            String(localized: "English. \(KeyboardParakeetDownload.wholeMegabytes(KeyboardParakeetDownload.bytes)) download on Wi-Fi.")
        case .multilingual:
            String(localized: "25 European languages, even mixed in one sentence. \(KeyboardParakeetDownload.wholeMegabytes(ParakeetUltraModel.expectedBytes)) download on Wi-Fi.")
        }
    }

    /// Picked in Settings: Multilingual downloads beside the engine Hex dictates with, on Wi-Fi
    /// or after Use mobile data; English stops that download (deleted unless complete) and gets
    /// English's model as Speech model in keyboard does. The model picked before stays, and keeps
    /// dictating English, until the new one is downloaded and has loaded once (`unpicked`).
    /// Use mobile data was for the other model's download: this one asks again.
    @MainActor
    func select() {
        guard self != Self.current else { return }
        SpeechModelDownloadNetwork.shared.forgetMobileData()
        MultilingualParakeetSettings().isEnabled = self == .multilingual
        DictationController.shared.multilingualParakeetChanged()
        DictationController.shared.startKeyboardParakeetDownloadIfWanted()
    }
}

extension SpeechModelChoice {
    /// The model to remove now, if any: Settings › Dictation › Model keeps only the picked one,
    /// but the other goes only once the picked one is downloaded and has loaded once (in Hex
    /// or the keyboard), so nobody is left with neither; a download that fails or stops leaves
    /// the other in place and in use. Never one Hex itself dictates with now.
    static func unpicked(
        picked: SpeechModelChoice,
        englishDownloaded: Bool,
        englishLoaded: Bool,
        multilingualDownloaded: Bool,
        multilingualLoaded: Bool,
        hexDictatesWith: KeyboardParakeetPlan.Model?
    ) -> KeyboardParakeetPlan.Model? {
        switch picked {
        case .multilingual:
            guard englishDownloaded, multilingualDownloaded, multilingualLoaded, hexDictatesWith != .parakeetV2 else { return nil }
            return .parakeetV2
        case .english:
            guard multilingualDownloaded, englishDownloaded, englishLoaded, hexDictatesWith != .parakeetUltra else { return nil }
            return .parakeetUltra
        }
    }
}

/// The Model row in the speech model card: Parakeet · Parakeet Ultra, what the picked one means,
/// and that a downloaded model stays.
struct SpeechModelChoiceRow: View {
    let choice: SpeechModelChoice
    var cohereNanoOn = false
    let onSelect: (SpeechModelChoice) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            SettingsAdaptiveRow(title: String(localized: "Model")) {
                SettingsSegments(
                    items: SpeechModelChoice.allCases,
                    selected: choice,
                    label: \.label,
                    onSelect: onSelect
                )
            }
            Text(choice.detail)
                .font(.subheadline)
                .foregroundStyle(HexTheme.textMuted)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("speech-model-choice-detail")
            if cohereNanoOn {
                Text("Cohere Transcribe is on in Labs and is used instead once ready, on Automatic or its 14 languages.")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("speech-model-cohere-override")
            }
            Text("Other languages use Apple's speech recognition. Switching models downloads the new one and removes the old.")
                .font(.footnote)
                .foregroundStyle(HexTheme.textFaint)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}
