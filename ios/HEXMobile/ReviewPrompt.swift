import Foundation

/// What else is going on when the main app could gently ask for an App Store review.
/// Only ever evaluated in the container app — never in the keyboard extension.
struct ReviewPromptMoment: Equatable {
    /// A link opened Hex since it last came to the front (keyboard handoff, Open Hex, setup, words file).
    var openedByLink = false
    /// Onboarding is finished and setup has no steps left.
    var setupComplete = true
    var setupSheet = false
    /// A Settings page is pushed over Home.
    var settingsPage = false
    /// Anything presented over Home (What's new, Safari, Send feedback, Acknowledgements, words file).
    var presenting = false
    /// Recording, transcribing, preparing a model, or requesting microphone permission.
    var dictationBusy = false
    var active = true
    var isSnapshot = false
}

/// Container-app-only App Store review prompt policy.
/// Fires at most once per `CFBundleShortVersionString` after the user has completed at least
/// `minimumDictations` successful dictations, and only on a calm, plain open of Home.
@MainActor
enum ReviewPrompt {
    static let minimumDictations = 10
    static let promptedVersionKey = "reviewPrompt.lastPromptedVersion"

    /// `--snap-state settings-review-prompt`: Home with Apple's native review sheet open.
    static var snapshotShows: Bool { SettingsSnapshotFixture.scene == "settings-review-prompt" }

    static var currentAppVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }

    static func shouldPrompt(
        dictationCount: Int,
        currentVersion: String,
        defaults: UserDefaults = .standard,
        at moment: ReviewPromptMoment
    ) -> Bool {
        guard !currentVersion.isEmpty,
              dictationCount >= minimumDictations,
              defaults.string(forKey: promptedVersionKey) != currentVersion,
              moment.active,
              moment.setupComplete,
              !moment.openedByLink,
              !moment.setupSheet,
              !moment.settingsPage,
              !moment.presenting,
              !moment.dictationBusy,
              !moment.isSnapshot else {
            return false
        }
        return true
    }

    static func recordPrompted(version: String, defaults: UserDefaults = .standard) {
        guard !version.isEmpty else { return }
        defaults.set(version, forKey: promptedVersionKey)
    }
}
