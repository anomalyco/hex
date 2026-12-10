import Foundation
import UIKit
import XCTest
@testable import HEX

final class SettingsHierarchyTests: XCTestCase {
    private var suiteName = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suiteName = "hex.tests.settings.(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    func testWideWindowsWidenThePageColumnAndThePracticeField() {
        // An iPhone keeps its column, the practice step included.
        XCTAssertEqual(HexLayout.column(for: .compact), 500)
        XCTAssertEqual(HexLayout.practiceColumn(for: .compact), 500)
        // A wide window's pages take the wider column, and the practice step the whole safe area.
        XCTAssertEqual(HexLayout.column(for: .regular), 680)
        XCTAssertNil(HexLayout.practiceColumn(for: .regular))
        // No size class reads as an iPhone.
        XCTAssertEqual(HexLayout.column(for: nil), 500)
        XCTAssertEqual(HexLayout.practiceColumn(for: nil), 500)
    }

    func testLiveDictationModeMapsCleanlyToExistingSettingsKeys() {
        let settings = LiveDictationSettings(defaults: defaults)
        // Default: preview on, typing off -> .preview
        XCTAssertEqual(LiveDictationMode.read(from: settings), .preview)

        LiveDictationMode.off.write(to: settings)
        XCTAssertFalse(settings.showsPreview)
        XCTAssertFalse(settings.typesIntoField)
        XCTAssertFalse(settings.wantsLiveWords)
        XCTAssertEqual(LiveDictationMode.read(from: settings), .off)

        LiveDictationMode.typeIntoField.write(to: settings)
        XCTAssertFalse(settings.showsPreview)
        XCTAssertTrue(settings.typesIntoField)
        XCTAssertTrue(settings.wantsLiveWords)
        XCTAssertEqual(LiveDictationMode.read(from: settings), .typeIntoField)

        LiveDictationMode.preview.write(to: settings)
        XCTAssertTrue(settings.showsPreview)
        XCTAssertFalse(settings.typesIntoField)
        XCTAssertTrue(settings.wantsLiveWords)
        XCTAssertEqual(LiveDictationMode.read(from: settings), .preview)
    }

    func testLegacyBothEnabledReadsAsTypeIntoField() {
        let settings = LiveDictationSettings(defaults: defaults)
        settings.showsPreview = true
        settings.typesIntoField = true
        XCTAssertEqual(LiveDictationMode.read(from: settings), .typeIntoField)
    }

    // MARK: - Labs › Smart context autocorrect

    @MainActor
    func testSmartContextAutocorrectIsOnUntilTurnedOffAndSaysWhereItsModelStands() {
        let settings = FullKeyboardSettings(defaults: defaults)
        XCTAssertTrue(settings.smartContextAutocorrect, "on by default for new/unset users")
        XCTAssertTrue(FullKeyboardSettings(defaults: nil).smartContextAutocorrect, "unset without App Group")
        settings.smartContextAutocorrect = false
        XCTAssertFalse(FullKeyboardSettings(defaults: defaults).smartContextAutocorrect, "explicit false preserved")
        XCTAssertEqual(defaults.object(forKey: "experiments.smartContextAutocorrect") as? Bool, false)
        settings.applyLaunchArguments(["HEX", "--experiment-quick-accents"])
        XCTAssertFalse(settings.smartContextAutocorrect)
        settings.applyLaunchArguments(["HEX", FullKeyboardSettings.smartContextLaunchArgument])
        XCTAssertTrue(settings.smartContextAutocorrect)
        XCTAssertEqual(defaults.object(forKey: "experiments.smartContextAutocorrect") as? Bool, true)

        XCTAssertTrue(settings.coreHapticsKeyTicks, "Steadier key haptics on by default for new/unset users")
        XCTAssertTrue(FullKeyboardSettings(defaults: nil).coreHapticsKeyTicks)
        settings.coreHapticsKeyTicks = false
        XCTAssertFalse(FullKeyboardSettings(defaults: defaults).coreHapticsKeyTicks, "explicit false preserved")
        XCTAssertEqual(defaults.object(forKey: "experiments.coreHapticsKeyTicks") as? Bool, false)
        settings.applyLaunchArguments(["HEX", FullKeyboardSettings.coreHapticsKeyTicksLaunchArgument])
        XCTAssertTrue(FullKeyboardSettings(defaults: defaults).coreHapticsKeyTicks)

        // The line under the switch, state by state, with the release's own size.
        func line(_ state: TypingLMDownload.State, installed: Int64? = nil, eligible: Bool = true) -> String {
            SmartContextStatus.line(eligible: eligible, state: state, installedBytes: installed)
        }
        XCTAssertEqual(line(.idle), "Not downloaded · 69.5\u{00A0}MB")
        XCTAssertEqual(
            SmartContextStatus.line(eligible: true, state: .idle, installedBytes: nil, downloadBytes: 35_000_000),
            "Not downloaded · 35\u{00A0}MB"
        )
        XCTAssertEqual(line(.downloading(0.4)), "Downloading…")
        XCTAssertEqual(line(.preparing), "Preparing model…")
        XCTAssertEqual(line(.idle, installed: 72_000_000), "Ready")
        XCTAssertEqual(line(.failed("It didn't download."), installed: nil), "It didn't download.")
        XCTAssertEqual(line(.idle, eligible: false), "Needs an iPhone with 6 GB of memory")
        XCTAssertEqual(line(.downloading(0.4), eligible: false), "Needs an iPhone with 6 GB of memory")

        // The release Hex downloads is one pinned file from Hex's own releases.
        let release = TypingLMModelStore.release
        XCTAssertEqual(release.downloadURL.absoluteString, "https://github.com/anomalyco/hex/releases/download/ios-typing-lm-v1/HexTypingLM-38M-v1-fp16.zip")
        XCTAssertEqual(release.bytes, 69_548_524)
        XCTAssertEqual(release.sha256.count, 64)
        // Room for the zip, what it unpacks to and the compiled copy at once.
        XCTAssertGreaterThanOrEqual(TypingLMInstaller.freeSpaceNeeded, 300_000_000)
        XCTAssertGreaterThan(TypingLMInstaller.freeSpaceNeeded, 3 * release.bytes)
        XCTAssertTrue(release.compiledName.hasSuffix(".mlmodelc"))
        XCTAssertEqual(TypingLMModelStore.archiveEntries, ["HexTypingLM.mlpackage", "tokenizer.json", "metadata.json", "LICENSES.md"])
    }

    @MainActor
    func testTypingLMDownloadAutoStartsOnlyOnUnmeteredWiFiAndRespectsOptOutAndRemove() {
        // Default shared instance never auto-starts under XCTest.
        TypingLMDownload.shared.startAutomaticallyIfNeeded()
        XCTAssertEqual(TypingLMDownload.shared.state, .idle)

        let holdOpen: TypingLMDownload.InstallRunner = { _, _ in
            try await Task.sleep(for: .seconds(30))
        }

        func makeDownloader(
            network: SpeechModelDownloadNetwork,
            eligible: Bool = true,
            installed: Bool = false,
            freeBytes: Int64? = TypingLMInstaller.freeSpaceNeeded
        ) -> TypingLMDownload {
            TypingLMDownload(
                defaults: defaults,
                network: network,
                isEligible: { eligible },
                isInstalled: { installed },
                freeBytes: { freeBytes },
                mayAutoDownloadInProcess: { true },
                install: holdOpen,
                remove: { 72_000_000 }
            )
        }

        // Ineligible (< 5 GB RAM) iPhone never auto-starts.
        let wifi = SpeechModelDownloadNetwork(defaults: defaults, isUnmetered: true, watchesConnection: false)
        let ineligible = makeDownloader(network: wifi, eligible: false)
        ineligible.startAutomaticallyIfNeeded()
        XCTAssertEqual(ineligible.state, .idle)

        // Already installed never auto-starts.
        let installed = makeDownloader(network: wifi, installed: true)
        installed.startAutomaticallyIfNeeded()
        XCTAssertEqual(installed.state, .idle)

        // Tight disk space (< 300 MB) stays quietly at .idle for auto, fails loudly for manual start.
        let tight = makeDownloader(network: wifi, freeBytes: TypingLMInstaller.freeSpaceNeeded - 1)
        tight.startAutomaticallyIfNeeded()
        XCTAssertEqual(tight.state, .idle)
        tight.start()
        if case .failed = tight.state {} else { XCTFail("manual start with low space should report failure") }

        // Explicit stored false blocks auto-download.
        let settings = FullKeyboardSettings(defaults: defaults)
        settings.smartContextAutocorrect = false
        let optedOut = makeDownloader(network: wifi)
        optedOut.startAutomaticallyIfNeeded()
        XCTAssertEqual(optedOut.state, .idle)
        defaults.removeObject(forKey: "experiments.smartContextAutocorrect")

        // Cellular / metered network waits until Wi-Fi arrives, pauses when leaving Wi-Fi, resumes back on Wi-Fi.
        let net = SpeechModelDownloadNetwork(defaults: defaults, isUnmetered: false, watchesConnection: false)
        let dl = makeDownloader(network: net)
        defer { dl.cancel() }
        dl.startAutomaticallyIfNeeded()
        XCTAssertEqual(dl.state, .idle)

        net.report(unmetered: true)
        XCTAssertEqual(dl.state, .downloading(0))

        net.report(unmetered: false)
        XCTAssertEqual(dl.state, .idle, "leaving Wi-Fi pauses automatic download")

        net.report(unmetered: true)
        XCTAssertEqual(dl.state, .downloading(0), "returning to Wi-Fi resumes automatic download")

        // User cancel suppresses auto-restart for the rest of the session.
        dl.cancel()
        XCTAssertEqual(dl.state, .idle)
        dl.startAutomaticallyIfNeeded()
        XCTAssertEqual(dl.state, .idle)
        net.report(unmetered: false)
        net.report(unmetered: true)
        XCTAssertEqual(dl.state, .idle)

        // Manual Remove persists across instances until Download or re-enabling the switch.
        XCTAssertEqual(dl.removeDownload(), 72_000_000)
        XCTAssertTrue(defaults.bool(forKey: TypingLMDownload.removedByUserKey))
        let nextLaunch = makeDownloader(network: wifi)
        defer { nextLaunch.cancel() }
        nextLaunch.startAutomaticallyIfNeeded()
        XCTAssertEqual(nextLaunch.state, .idle, "Remove prevents auto re-download across launches")

        nextLaunch.switchTurnedOn()
        XCTAssertFalse(defaults.bool(forKey: TypingLMDownload.removedByUserKey))
        XCTAssertEqual(nextLaunch.state, .downloading(0), "re-enabling switch clears Remove guard")
        nextLaunch.switchTurnedOff()
        XCTAssertEqual(nextLaunch.state, .idle)

        // Manual Download also clears Remove guard.
        _ = nextLaunch.removeDownload()
        nextLaunch.start()
        XCTAssertFalse(defaults.bool(forKey: TypingLMDownload.removedByUserKey))
        XCTAssertEqual(nextLaunch.state, .downloading(0))
        nextLaunch.cancel()
    }
    // MARK: - What's new

    private func list(_ version: String) -> WhatsNewRelease {
        WhatsNewRelease(version: version, items: [])
    }

    @MainActor
    func testWhatsNewPicksTheNewestListAtOrBelowTheVersion() {
        let lists = [list("1.0.7"), list("1.0.5")]
        XCTAssertNil(WhatsNew.release(forAppVersion: "1.0.4", in: lists))
        XCTAssertEqual(WhatsNew.release(forAppVersion: "1.0.5", in: lists)?.version, "1.0.5")
        // A version without a list of its own keeps the last one, which has shown by then.
        XCTAssertEqual(WhatsNew.release(forAppVersion: "1.0.6", in: lists)?.version, "1.0.5")
        XCTAssertEqual(WhatsNew.release(forAppVersion: "1.0.10", in: lists)?.version, "1.0.7")
        // TestFlight stays at 9.0.0, above every App Store version: the newest list.
        XCTAssertEqual(WhatsNew.release(forAppVersion: "9.0.0", in: lists)?.version, "1.0.7")
        XCTAssertEqual(WhatsNew.release(forAppVersion: "9.0.0")?.version, "1.0.5")
        XCTAssertNil(WhatsNew.release(forAppVersion: "1.0.4"))
    }

    @MainActor
    func testWhatsNewNeverShowsOnAFirstRunAndStaysSeenAfterSetup() {
        XCTAssertNil(WhatsNew.decideAtLaunch(list("1.0.5"), defaults: defaults, firstRun: true))
        XCTAssertEqual(defaults.string(forKey: WhatsNew.seenKey), "1.0.5")
        XCTAssertNil(WhatsNew.decideAtLaunch(list("1.0.5"), defaults: defaults, firstRun: false))
    }

    @MainActor
    func testWhatsNewShowsOnceAfterAnUpdate() {
        // Updated from 1.0.4, which never saved a list.
        XCTAssertEqual(WhatsNew.decideAtLaunch(list("1.0.5"), defaults: defaults, firstRun: false)?.version, "1.0.5")
        WhatsNew.markSeen(list("1.0.5"), defaults: defaults)
        XCTAssertNil(WhatsNew.decideAtLaunch(list("1.0.5"), defaults: defaults, firstRun: false))
        // A later release's list shows once in its turn; a version without one shows nothing.
        XCTAssertEqual(WhatsNew.decideAtLaunch(list("1.0.7"), defaults: defaults, firstRun: false)?.version, "1.0.7")
        XCTAssertNil(WhatsNew.decideAtLaunch(nil, defaults: defaults, firstRun: false))
    }

    @MainActor
    func testWhatsNewWaitsForAPlainOpenOverHome() {
        let due = list("1.0.5")
        XCTAssertEqual(WhatsNew.shows(due, at: WhatsNewMoment()), due)
        XCTAssertNil(WhatsNew.shows(nil, at: WhatsNewMoment()))
        let blocked = [
            WhatsNewMoment(openedByLink: true), // the keyboard's hand-off or Open Hex, a words file, setup
            WhatsNewMoment(shownThisLaunch: true),
            WhatsNewMoment(setupSheet: true),
            WhatsNewMoment(settingsPage: true),
            WhatsNewMoment(presenting: true), // a words file's review, Safari, Acknowledgements
            WhatsNewMoment(dictationBusy: true), // recording, transcribing, asking for the microphone
            WhatsNewMoment(active: false), // iOS's microphone prompt, the screen locking
        ]
        for moment in blocked {
            XCTAssertNil(WhatsNew.shows(due, at: moment), "\(moment)")
        }
    }

    @MainActor
    func testEveryWhatsNewItemHasItsPicture() {
        let items = WhatsNew.releases.flatMap(\.items)
        XCTAssertFalse(items.contains { $0.picture == "feedback" })
        for item in items {
            XCTAssertNotNil(UIImage(named: item.imageName), item.picture)
        }
    }

    // MARK: - Container-app review prompt

    @MainActor
    func testKeyboardBridgeTracksSuccessfulDictationCount() {
        let bridge = KeyboardBridge(defaults: defaults)
        XCTAssertEqual(bridge.successfulDictationCount, 0)
        XCTAssertEqual(bridge.recordSuccessfulDictation(), 1)
        XCTAssertEqual(bridge.recordSuccessfulDictation(), 2)
        XCTAssertEqual(bridge.successfulDictationCount, 2)
        XCTAssertEqual(defaults.integer(forKey: "successful_dictation_count"), 2)
    }

    @MainActor
    func testReviewPromptWaitsForTenDictationsAndFiresOncePerVersion() {
        let calm = ReviewPromptMoment()
        XCTAssertFalse(ReviewPrompt.shouldPrompt(dictationCount: 0, currentVersion: "1.0.6", defaults: defaults, at: calm))
        XCTAssertFalse(ReviewPrompt.shouldPrompt(dictationCount: 9, currentVersion: "1.0.6", defaults: defaults, at: calm))
        XCTAssertTrue(ReviewPrompt.shouldPrompt(dictationCount: 10, currentVersion: "1.0.6", defaults: defaults, at: calm))

        ReviewPrompt.recordPrompted(version: "1.0.6", defaults: defaults)
        XCTAssertFalse(ReviewPrompt.shouldPrompt(dictationCount: 25, currentVersion: "1.0.6", defaults: defaults, at: calm))
        // A newer App Store version may ask again once.
        XCTAssertTrue(ReviewPrompt.shouldPrompt(dictationCount: 25, currentVersion: "1.0.7", defaults: defaults, at: calm))
        XCTAssertFalse(ReviewPrompt.shouldPrompt(dictationCount: 25, currentVersion: "", defaults: defaults, at: calm))
    }

    @MainActor
    func testReviewPromptBlocksDuringSetupLinksOrActiveDictation() {
        let blocked = [
            ReviewPromptMoment(openedByLink: true),
            ReviewPromptMoment(setupComplete: false),
            ReviewPromptMoment(setupSheet: true),
            ReviewPromptMoment(settingsPage: true),
            ReviewPromptMoment(presenting: true),
            ReviewPromptMoment(dictationBusy: true),
            ReviewPromptMoment(active: false),
            ReviewPromptMoment(isSnapshot: true),
        ]
        for moment in blocked {
            XCTAssertFalse(
                ReviewPrompt.shouldPrompt(dictationCount: 12, currentVersion: "1.0.6", defaults: defaults, at: moment),
                "\(moment)"
            )
        }
    }

    func testAppStoreReviewAndSiteLinksUseProductionURLs() {
        XCTAssertEqual(HexLinks.site.absoluteString, "https://anoma.ly/hex")
        XCTAssertEqual(HexLinks.privacyPolicy.absoluteString, "https://anoma.ly/hex/privacy")
        XCTAssertEqual(HexLinks.support.absoluteString, "https://anoma.ly/hex/iphone")
        XCTAssertEqual(HexLinks.reportIssue.absoluteString, "https://github.com/anomalyco/hex/issues/new/choose")
        XCTAssertEqual(HexLinks.feedbackEmail, "hex@anoma.ly")
        XCTAssertEqual(
            HexLinks.appStoreReview.absoluteString,
            "itms-apps://itunes.apple.com/app/id6836837368?action=write-review"
        )

        let mailto = HexLinks.feedbackEmailURL(
            appVersion: "1.0.7",
            appBuild: "42",
            iosVersion: "26.2",
            modelIdentifier: "iPhone17,1"
        )
        let components = URLComponents(url: mailto, resolvingAgainstBaseURL: false)
        XCTAssertEqual(components?.scheme, "mailto")
        XCTAssertEqual(components?.path, HexLinks.feedbackEmail)
        XCTAssertEqual(components?.queryItems?.first { $0.name == "subject" }?.value, "Hex for iPhone")
        XCTAssertEqual(
            components?.queryItems?.first { $0.name == "body" }?.value,
            "\n\nHex 1.0.7 (42)\niOS 26.2\niPhone17,1"
        )
    }
}
